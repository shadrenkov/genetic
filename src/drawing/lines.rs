//! The relations of a picture as markup: the line of every relation, a typed line with the heads of its look, a band
//! as an outline and a fill and a group of bands as one shape, a step of a sequence with its head; the gaps where a
//! line passes under another; the dashes counted from a shared end; the label of a relation on its plate, with its
//! step number and the underline of its hint; the hover rail, which carries the hint; the signals that ride the lines.
//! Computes no route: it draws the points the geometry gave, rounds their corners, and moves the ends of a line onto
//! the volume of the node they meet.

use crate::picture::{Crossed, EdgeGeometry, GeometryFile};
use crate::pixels::{Area, grown, overlaps};
use crate::looks::{
    ARROW_HEAD_UNDER, ARROW_TIP_GAP, BAND_OUTLINE, BandShape, DASHED_RELATION, Head, LineLook, NodeTypes, SECURITY_RELATION, band_head_back,
    line_dash_period,
};
use crate::random::Random;
use crate::settings::{RenderSettings, SequenceSettings, StepColor};
use crate::spec::{LineStyle, SignalWords};
use crate::looks::line_rect;
use crate::drawing::svg::{escape, has_link, number4, plate_at, render_plate, shadow_layers, share, type_list, wrap_in_link};
use crate::looks::{HEAD_TILT, SMOOTH_EXTENT, SMOOTH_HANDLE};
use crate::text::number;
use crate::text;
use std::fmt::Write;

/// Line corner radius.
pub(crate) const CORNER_RADIUS: f64 = 8.0;

/// Line class and arrowhead marker by relation variant.
fn arrow_classes(variant: &str) -> (&'static str, &'static str, &'static str) {
    match variant {
        "emphasis" => ("a-emphasis", "arrowhead-emphasis", "t-emphasis"),
        "security" => ("a-security", "arrowhead-security", "t-security-line"),
        _ => ("a-default", "arrowhead", "t-muted"),
    }
}

/// A turn smaller than this, radians, is no corner: the line runs straight on.
const STRAIGHT_TURN: f64 = 1e-6;

/// A corner whose curve would reach less than this along its sides, pixels, stays sharp.
const LEAST_REACH: f64 = 1.0;

/// Halvings that find the parameter of a curve at a coordinate.
const CURVE_HALVINGS: usize = 48;

/// A stroke of a drawn line: a straight piece, or the cubic curve of a smooth corner.
#[derive(Debug, Clone, Copy)]
enum Stroke {
    Straight([[f64; 2]; 2]),
    Curve([[f64; 2]; 4]),
}

impl Stroke {
    fn at(&self, t: f64) -> [f64; 2] {
        match self {
            Stroke::Straight([a, b]) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
            Stroke::Curve(points) => {
                let u = 1.0 - t;
                let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                let mix = |axis: usize| (0..4).map(|index| weights[index] * points[index][axis]).sum();
                [mix(0), mix(1)]
            }
        }
    }

    fn start(&self) -> [f64; 2] {
        match self {
            Stroke::Straight([a, _]) => *a,
            Stroke::Curve(points) => points[0],
        }
    }

    fn end(&self) -> [f64; 2] {
        match self {
            Stroke::Straight([_, b]) => *b,
            Stroke::Curve(points) => points[3],
        }
    }

    /// The part of the stroke between the parameters `from` and `to`.
    fn part(&self, from: f64, to: f64) -> Stroke {
        match *self {
            Stroke::Straight(_) => Stroke::Straight([self.at(from), self.at(to)]),
            Stroke::Curve(points) => {
                let split = |[a, b, c, d]: [[f64; 2]; 4], t: f64| {
                    let mid = |p: [f64; 2], q: [f64; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                    let (ab, bc, cd) = (mid(a, b), mid(b, c), mid(c, d));
                    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
                    let point = mid(abc, bcd);
                    ([a, ab, abc, point], [point, bcd, cd, d])
                };
                let head = if to < 1.0 { split(points, to).0 } else { points };
                let curve = if from > 0.0 { split(head, from / to).1 } else { head };
                Stroke::Curve(curve)
            }
        }
    }

    /// The length of the stroke; a curve's that of a polyline of CURVE_LENGTH_STEPS pieces along it.
    fn length(&self) -> f64 {
        let distance = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        match self {
            Stroke::Straight([a, b]) => distance(*a, *b),
            Stroke::Curve(_) => (0..CURVE_LENGTH_STEPS)
                .map(|step| distance(self.at(step as f64 / CURVE_LENGTH_STEPS as f64), self.at((step + 1) as f64 / CURVE_LENGTH_STEPS as f64)))
                .sum(),
        }
    }

    /// The parameter where the stroke's coordinate along `axis` reaches `value`; the stroke runs along it without
    /// turning back.
    fn reaching(&self, axis: [f64; 2], value: f64) -> f64 {
        let along = |t: f64| {
            let point = self.at(t);
            point[0] * axis[0] + point[1] * axis[1]
        };
        match self {
            Stroke::Straight(_) => {
                let (from, to) = (along(0.0), along(1.0));
                if to - from > 0.0 { ((value - from) / (to - from)).clamp(0.0, 1.0) } else { 0.0 }
            }
            Stroke::Curve(_) => {
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..CURVE_HALVINGS {
                    let middle = (low + high) / 2.0;
                    if along(middle) < value { low = middle } else { high = middle }
                }
                (low + high) / 2.0
            }
        }
    }
}

/// A corner of a drawn line: its vertex, how far its curve reaches along each side, and how far the curve of the
/// line's one radius reaches at that turn. It reaches less only where the pieces of the line leave no room for it —
/// a corner of another radius, which `genetic check` names. `head_room` — how far the piece between the corner and a
/// head at the line's end leaves its curve: the piece less the part of the head's cut the curve may not run under;
/// infinite for a corner beside no head.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Corner {
    pub at: [f64; 2],
    pub reach: f64,
    pub full: f64,
    pub head_room: f64,
}

/// A line as drawn: every corner of one radius. Its polyline — a jog shorter than two corners, between two opposite
/// turns, laid as a slant, so that its two corners turn less than a right angle each with the full radius and meet
/// in an S —, its corners, and its strokes, each with the pieces of the polyline it lies along: a straight one, a
/// curve the two it joins.
struct DrawnLine {
    points: Vec<[f64; 2]>,
    corners: Vec<Corner>,
    strokes: Vec<(Stroke, [usize; 2])>,
}

fn unit(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    if length > 0.0 { [(to[0] - from[0]) / length, (to[1] - from[1]) / length] } else { [0.0, 0.0] }
}

/// The line through `points` drawn with corners of `radius`; `backs` — how far each end is cut back under a head
/// (`DrawnLine::cut`): the curve of a corner beside an end may run HEAD_TILT of its reach under the head, no further. A curve of the
/// radius reaches SMOOTH_EXTENT radii from a right-angled vertex along each side, and as a circle's tangent does at
/// another turn: `tan(turn / 2)` of that. A piece between two corners gives each the reach it needs, an end piece
/// gives its corner the whole of it; where a piece is too short for that, its corners share it in proportion — a
/// corner of another radius. A jog between two opposite right turns, shorter than two reaches, is laid as a slant:
/// its corners turn by the angle whose two curves of the full radius fill it, the offset
/// `2 SMOOTH_EXTENT radius (1 − cos turn)` of the jog. A crossing on either piece of a corner (`crossed`) shortens its
/// curve to end `crossed.room` before the crossing, so the crossing stands on a straight piece of both its lines and
/// never on a curve that reads as a turn into the other line; never below LEAST_REACH.
fn drawn_line(points: &[[f64; 2]], radius: f64, backs: [f64; 2], crossed: &Crossed) -> DrawnLine {
    let right = radius * SMOOTH_EXTENT;
    let mut points = points.to_vec();
    let count = points.len();
    let cross = |[a, b, c]: [[f64; 2]; 3]| (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    let square = |[a, b, c]: [[f64; 2]; 3]| {
        let (u, v) = (unit(a, b), unit(b, c));
        (u[0] * v[0] + u[1] * v[1]).abs() < STRAIGHT_TURN && u != [0.0, 0.0] && v != [0.0, 0.0]
    };
    let mut index = 1;
    while index + 2 < count {
        let [a, b, c, d] = [points[index - 1], points[index], points[index + 1], points[index + 2]];
        let jog = (c[0] - b[0]).hypot(c[1] - b[1]);
        let opposite = cross([a, b, c]) * cross([b, c, d]) < 0.0;
        if jog < 2.0 * right && square([a, b, c]) && square([b, c, d]) && opposite {
            let turn = (1.0 - jog / (2.0 * right)).acos();
            let shift = jog / (2.0 * turn.tan());
            let (before, after) = (unit(a, b), unit(c, d));
            points[index] = [b[0] - before[0] * shift, b[1] - before[1] * shift];
            points[index + 1] = [c[0] + after[0] * shift, c[1] + after[1] * shift];
            index += 2;
        } else {
            index += 1;
        }
    }
    let piece = |index: usize| (points[index + 1][0] - points[index][0]).hypot(points[index + 1][1] - points[index][1]);
    let mut full = vec![0.0; count];
    for index in 1..count.saturating_sub(1) {
        let (u, v) = (unit(points[index - 1], points[index]), unit(points[index], points[index + 1]));
        let turn = (u[0] * v[0] + u[1] * v[1]).clamp(-1.0, 1.0).acos();
        if u != [0.0, 0.0] && v != [0.0, 0.0] && turn > STRAIGHT_TURN && turn < std::f64::consts::PI - STRAIGHT_TURN {
            // A right angle exactly: the trigonometry would leave a rounding.
            full[index] = if (u[0] * v[0] + u[1] * v[1]).abs() < STRAIGHT_TURN { right } else { right * (turn / 2.0).tan() };
        }
    }
    let mut reach = full.clone();
    let under = |back: f64, corner: usize| (back - HEAD_TILT * full[corner]).max(0.0);
    for index in 0..count.saturating_sub(1) {
        let ends = if index == 0 { under(backs[0], index + 1) } else { 0.0 } + if index + 2 == count { under(backs[1], index) } else { 0.0 };
        let room = (piece(index) - ends).max(0.0);
        let wanted = full[index] + full[index + 1];
        if wanted > room {
            reach[index] = reach[index].min(room * full[index] / wanted);
            reach[index + 1] = reach[index + 1].min(room * full[index + 1] / wanted);
        }
    }
    for index in 1..count.saturating_sub(1) {
        let corner = points[index];
        for &point in &crossed.points {
            let on = |other: [f64; 2]| {
                let (along, across) = ((point[0] - corner[0]) * (other[0] - corner[0]) + (point[1] - corner[1]) * (other[1] - corner[1]),
                    (point[0] - corner[0]) * (other[1] - corner[1]) - (point[1] - corner[1]) * (other[0] - corner[0]));
                let length = (other[0] - corner[0]).hypot(other[1] - corner[1]);
                length > 0.0 && across.abs() <= SAME_POINT * length && along >= 0.0 && along <= length * length
            };
            if on(points[index - 1]) || on(points[index + 1]) {
                let distance = (point[0] - corner[0]).hypot(point[1] - corner[1]);
                reach[index] = reach[index].min((distance - crossed.room).max(LEAST_REACH));
            }
        }
    }
    let mut corners = Vec::new();
    let mut strokes = Vec::new();
    let mut start = points[0];
    for index in 1..count.saturating_sub(1) {
        let [p, c, n] = [points[index - 1], points[index], points[index + 1]];
        if reach[index] < LEAST_REACH {
            strokes.push((Stroke::Straight([start, c]), [index - 1; 2]));
            start = c;
            continue;
        }
        let incoming = (c[0] - p[0]).hypot(c[1] - p[1]);
        let outgoing = (n[0] - c[0]).hypot(n[1] - c[1]);
        let along_in = |distance: f64| [c[0] - (c[0] - p[0]) / incoming * distance, c[1] - (c[1] - p[1]) / incoming * distance];
        let along_out = |distance: f64| [c[0] + (n[0] - c[0]) / outgoing * distance, c[1] + (n[1] - c[1]) / outgoing * distance];
        let extent = reach[index];
        strokes.push((Stroke::Straight([start, along_in(extent)]), [index - 1; 2]));
        strokes.push((Stroke::Curve([along_in(extent), along_in(extent * SMOOTH_HANDLE), along_out(extent * SMOOTH_HANDLE), along_out(extent)]), [index - 1, index]));
        let beside = |end: usize, piece_index: usize| if backs[end] > 0.0 { piece(piece_index) - under(backs[end], index) } else { f64::INFINITY };
        let head_room = match (index == 1, index + 2 == count) {
            (true, true) => beside(0, 0).min(beside(1, index)),
            (true, false) => beside(0, 0),
            (false, true) => beside(1, index),
            (false, false) => f64::INFINITY,
        };
        corners.push(Corner { at: c, reach: extent, full: full[index], head_room });
        start = along_out(extent);
    }
    strokes.push((Stroke::Straight([start, points[count - 1]]), [count.saturating_sub(2); 2]));
    DrawnLine { points, corners, strokes }
}

impl DrawnLine {
    /// Where on the strokes along `piece` the coordinate along `axis` reaches `value`: a stroke and its parameter.
    fn locate(&self, piece: usize, axis: [f64; 2], value: f64) -> (usize, f64) {
        let along = |point: [f64; 2]| point[0] * axis[0] + point[1] * axis[1];
        let on: Vec<usize> = (0..self.strokes.len()).filter(|&index| (self.strokes[index].1[0]..=self.strokes[index].1[1]).contains(&piece)).collect();
        for &index in &on {
            let stroke = &self.strokes[index].0;
            if along(stroke.end()) >= value {
                return (index, if along(stroke.start()) >= value { 0.0 } else { stroke.reaching(axis, value) });
            }
        }
        on.last().map_or((self.strokes.len() - 1, 1.0), |&index| (index, 1.0))
    }

    /// The parts of the line as drawn, the cuts taken out: each end `backs` under its head, along its end piece, and
    /// around every gap point on a piece of `original` — the polyline before its jogs were laid as slants —
    /// CROSSING_GAP on both sides, across the line that crosses there, and the stretches a line drawn before already
    /// draws (`Merged`). The corners are laid on the whole line first, so a cut takes part of a curve, never its radius.
    fn cut(&self, original: &[[f64; 2]], backs: [f64; 2], gaps: &[[f64; 2]], merged: &Merged) -> Vec<Vec<Stroke>> {
        let count = original.len();
        let mut cuts: Vec<StrokeCut> = merged.cuts.clone();
        let first = unit(original[0], original[1]);
        let last = unit(original[count - 2], original[count - 1]);
        let along = |point: [f64; 2], axis: [f64; 2]| point[0] * axis[0] + point[1] * axis[1];
        if backs[0] > 0.0 {
            cuts.push(((0, 0.0), self.locate(0, first, along(original[0], first) + backs[0])));
        }
        if backs[1] > 0.0 {
            cuts.push((self.locate(count - 2, last, along(original[count - 1], last) - backs[1]), (self.strokes.len() - 1, 1.0)));
        }
        for (index, pair) in original.windows(2).enumerate() {
            let (start, end) = (pair[0], pair[1]);
            let length = (end[0] - start[0]).hypot(end[1] - start[1]);
            let mut at: Vec<f64> = gaps
                .iter()
                .filter(|gap| {
                    let on_line = if start[1] == end[1] { gap[1] == start[1] } else { gap[0] == start[0] };
                    let along = (gap[0] - start[0]).hypot(gap[1] - start[1]);
                    on_line && along > 0.0 && along < length
                        && (gap[0] - start[0]) * (end[0] - start[0]) + (gap[1] - start[1]) * (end[1] - start[1]) > 0.0
                })
                .map(|gap| (gap[0] - start[0]).hypot(gap[1] - start[1]))
                .collect();
            at.sort_by(f64::total_cmp);
            // Several lines crossing at one point (a shared trunk) or close crossings give one merged gap.
            at.dedup_by(|next, previous| *next - *previous < 2.0 * CROSSING_GAP);
            let axis = unit(start, end);
            for distance in at {
                let middle = along(start, axis) + distance;
                cuts.push((self.locate(index, axis, middle - CROSSING_GAP), self.locate(index, axis, middle + CROSSING_GAP)));
            }
        }
        cuts.sort_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
        let mut parts: Vec<Vec<Stroke>> = vec![Vec::new()];
        let mut from = (0, 0.0);
        let take = |parts: &mut Vec<Vec<Stroke>>, from: (usize, f64), to: (usize, f64)| {
            for index in from.0..=to.0 {
                let low = if index == from.0 { from.1 } else { 0.0 };
                let high = if index == to.0 { to.1 } else { 1.0 };
                if high > low {
                    let stroke = self.strokes[index].0;
                    parts.last_mut().expect("a part is open").push(if low == 0.0 && high == 1.0 { stroke } else { stroke.part(low, high) });
                }
            }
        };
        for (cut_from, cut_to) in cuts {
            if (cut_from.0, cut_from.1) > (from.0, from.1) {
                take(&mut parts, from, cut_from);
                parts.push(Vec::new());
            }
            if (cut_to.0, cut_to.1) > (from.0, from.1) {
                from = cut_to;
            }
        }
        take(&mut parts, from, (self.strokes.len() - 1, 1.0));
        parts.into_iter().filter(|part| part.iter().map(Stroke::length).sum::<f64>() > 0.0).collect()
    }
}

/// The path of strokes: a subpath for each part.
fn stroke_path(parts: &[Vec<Stroke>]) -> String {
    let mut path = String::new();
    for part in parts {
        let Some(first) = part.first() else { continue };
        let start = first.start();
        if !path.is_empty() {
            path.push(' ');
        }
        let _ = write!(path, "M {} {}", number(start[0]), number(start[1]));
        for stroke in part {
            match stroke {
                Stroke::Straight([_, end]) => {
                    let _ = write!(path, " L {} {}", number(end[0]), number(end[1]));
                }
                Stroke::Curve([_, first, second, end]) => {
                    let _ = write!(
                        path,
                        " C {} {} {} {} {} {}",
                        number(first[0]),
                        number(first[1]),
                        number(second[0]),
                        number(second[1]),
                        number(end[0]),
                        number(end[1])
                    );
                }
            }
        }
    }
    path
}

/// The line of a relation with smooth rounded corners of CORNER_RADIUS, each kept clear of its crossings.
fn edge_path(edge: &EdgeGeometry) -> String {
    let drawn = drawn_line(&edge.points, CORNER_RADIUS, [0.0; 2], &edge.crossed);
    stroke_path(&[drawn.strokes.iter().map(|(stroke, _)| *stroke).collect()])
}

/// Straight pieces a curve of a smooth corner is measured by: its length is the length of a polyline this fine.
const CURVE_LENGTH_STEPS: usize = 32;

/// The line of a band as drawn, its corners of the band's one radius. The corner before its head ends its curve at the
/// back of the head, as a line's corner does under its head (`drawn_line`): a curve that ran on under the head would
/// meet its back off the head's middle and aslant, and the outline of the head would show across the band there.
fn band_line(points: &[[f64; 2]], band: &BandShape) -> DrawnLine {
    drawn_line(points, band.turn_radius(), [0.0, crate::looks::band_head_back(band)], &Crossed::default())
}

/// The corners of the line of `edge` as the picture draws it: of a line of its type's `look`, of a band of it, or a
/// plain line; each with how far it reaches and how far the line's one radius reaches.
pub(crate) fn drawn_corners(edge: &EdgeGeometry, look: Option<&LineLook>) -> Vec<Corner> {
    if edge.points.len() < 3 {
        return Vec::new();
    }
    match look {
        Some(look) if look.band.is_some() => {
            let band = look.band.as_ref().expect("a band");
            // A band's corner before its head turns on the room its head leaves (`band_line`): its one radius there.
            band_line(&edge.points, band).corners.into_iter().map(|corner| Corner { full: corner.full.min(corner.head_room.max(0.0)), ..corner }).collect()
        }
        Some(look) => {
            let mut points = edge.points.clone();
            drawn_line(&edge.points, CORNER_RADIUS, cut_under_heads(&mut points, look, ARROW_TIP_GAP), &edge.crossed).corners
        }
        None => drawn_line(&edge.points, CORNER_RADIUS, [0.0, plain_back(&edge.points)], &edge.crossed).corners,
    }
}

/// How long the piece at each end of a relation's line must be, pixels, at its source and at its target, for the
/// corner beside it to turn on the line's one radius (`drawn_corners`): the corner's reach and the part of the head's
/// cut its curve may not run under; a band's corner ends its curve at the back of its head (`looks::band_turn_room`).
pub(crate) fn end_piece_room(look: Option<&LineLook>) -> [f64; 2] {
    let reach = CORNER_RADIUS * SMOOTH_EXTENT;
    let with_head = |back: f64| reach + (back - HEAD_TILT * reach).max(0.0);
    match look {
        Some(look) if look.band.is_some() => {
            let band = look.band.as_ref().expect("a band");
            [band.turn_radius() * SMOOTH_EXTENT, crate::looks::band_turn_room(band)]
        }
        Some(look) => [&look.start, &look.end].map(|head| with_head(head.as_ref().map_or(0.0, |head| ARROW_TIP_GAP + head.cut * look.width))),
        None => [reach, with_head(ARROW_TIP_GAP + ARROW_HEAD_UNDER)],
    }
}

/// How far a plain line ends back from its point under its head: the head's tip gap and what lies under it, half its
/// last piece at most.
fn plain_back(points: &[[f64; 2]]) -> f64 {
    let last = points.len() - 1;
    let piece = (points[last][0] - points[last - 1][0]).hypot(points[last][1] - points[last - 1][1]);
    if piece > 0.0 { (ARROW_TIP_GAP + ARROW_HEAD_UNDER).min(piece / 2.0) } else { 0.0 }
}

/// How far a band's body ends back from the end of its line.
fn band_back(points: &[[f64; 2]], body: &[[f64; 2]]) -> f64 {
    let (end, cut) = (points[points.len() - 1], body[body.len() - 1]);
    (end[0] - cut[0]).hypot(end[1] - cut[1])
}

fn edge_attributes(edge: &EdgeGeometry) -> String {
    let label = edge
        .label
        .as_ref()
        .map(|label| {
            let title: Vec<&str> = label
                .text
                .lines()
                .chain(label.technology.as_deref())
                .collect();
            format!(r#" data-edge-label="{}""#, escape(&title.join(" ")))
        })
        .unwrap_or_default();
    // The type of a line with a look: the legend lights its lines by it.
    let kind = edge.kind.as_ref().map(|kind| format!(r#" data-edge-kind="{}""#, escape(kind))).unwrap_or_default();
    format!(
        r#"data-edge-from="{}" data-edge-to="{}" data-edge-id="{}"{kind}{label}{}"#,
        escape(&edge.from),
        escape(&edge.to),
        escape(&edge.id),
        has_link(edge.href.as_deref())
    )
}

/// The look of a relation of a type with a relation look; none — the line of every relation.
pub(crate) fn line_look(edge: &EdgeGeometry, types: &NodeTypes) -> Option<LineLook> {
    let kind = edge.kind.as_deref()?;
    LineLook::of(kind, types.get(kind)?)
}

/// The lines as they are drawn over the volumes: an end of a line on the bottom of a node with a volume moves down
/// onto the bottom of the volume, an end on the right side of a stack moves right onto its right side — the end
/// with the head and the start alike. `volumes` — the box of every node with a volume and how far the volume
/// reaches, `[right, down]`. An end moves only along its piece of the line and not past the other end of it.
pub(crate) fn landed(points: &[[f64; 2]], volumes: &[(Area, [f64; 2])]) -> Vec<[f64; 2]> {
    let mut points = points.to_vec();
    let last = points.len() - 1;
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    for (end, next) in [(0, 1), (last, last.saturating_sub(1))] {
        let ([x, y], [next_x, next_y]) = (points[end], points[next]);
        for &([left, top, right, bottom], [aside, down]) in volumes {
            if down > 0.0 && near(y, bottom) && left - 0.5 <= x && x <= right + 0.5 && near(next_x, x) && next_y > y + down {
                points[end][1] += down;
                break;
            }
            if aside > 0.0 && near(x, right) && top - 0.5 <= y && y <= bottom + 0.5 && near(next_y, y) && next_x > x + aside {
                points[end][0] += aside;
                break;
            }
        }
    }
    points
}

/// The lines as they are drawn on to the outlines of shaped nodes: an end on a side of the box of a shaped node goes
/// on along its own piece into the box, to the first point of the outline it meets coming from outside; an end whose
/// piece misses the outline stays on the box. `outlines` — the box of every shaped node and its outline flattened.
pub(crate) fn drawn_on(points: &[[f64; 2]], outlines: &[(Area, Vec<Vec<[f64; 2]>>)]) -> Vec<[f64; 2]> {
    let mut points = points.to_vec();
    if outlines.is_empty() || points.len() < 2 {
        return points;
    }
    let last = points.len() - 1;
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    for (end, next) in [(0, 1), (last, last - 1)] {
        let ([x, y], [next_x, next_y]) = (points[end], points[next]);
        for ([left, top, right, bottom], body) in outlines {
            let on_side = ((near(x, *left) || near(x, *right)) && *top - 0.5 <= y && y <= *bottom + 0.5)
                || ((near(y, *top) || near(y, *bottom)) && *left - 0.5 <= x && x <= *right + 0.5);
            if !on_side {
                continue;
            }
            let reach = (right - left).max(bottom - top);
            if let Some(hit) = crate::shapes::first_hit(body, [x, y], [x - next_x, y - next_y])
                && (hit[0] - x).hypot(hit[1] - y) <= reach
            {
                points[end] = [crate::pixels::round(hit[0]), crate::pixels::round(hit[1])];
            }
            break;
        }
    }
    points
}

/// The label of relation `own` lies over something drawn: a relation line (its own included — a line under the
/// text makes it unreadable), a trunk, a frame border, a node, another relation label or a frame title.
pub(crate) fn label_lies_over(geometry: &GeometryFile, own: usize, margin: f64) -> bool {
    let Some(label) = &geometry.edges[own].label else {
        return false;
    };
    let area = grown(label.text_box.area(), margin);
    let lines = geometry
        .edges
        .iter()
        .flat_map(|edge| edge.points.windows(2).map(|pair| line_rect(pair[0], pair[1])));
    let borders = geometry.frames.iter().flat_map(|frame| {
        let (left, top, right, bottom) = (frame.x, frame.y, frame.x + frame.width, frame.y + frame.height);
        [
            line_rect([left, top], [right, top]),
            line_rect([left, bottom], [right, bottom]),
            line_rect([left, top], [left, bottom]),
            line_rect([right, top], [right, bottom]),
        ]
    });
    let nodes = geometry
        .nodes
        .iter()
        .map(|node| node.area());
    let labels = geometry
        .edges
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != own)
        .filter_map(|(_, edge)| edge.label.as_ref())
        .map(|other| other.text_box.area());
    let titles = geometry.frames.iter().map(|frame| frame.title.area());
    let trunks = geometry.trunks.iter().map(|trunk| line_rect(trunk.from, trunk.to));
    lines
        .chain(trunks)
        .chain(geometry.activations.iter().map(|bar| bar.area()))
        .chain(borders)
        .chain(nodes)
        .chain(labels)
        .chain(titles)
        .any(|other| overlaps(area, other))
}

/// The colour class of the steps of a sequence that leave a node of the type `tone`; none — the colour of the
/// relations of every diagram, by the classes of the styles. The class sets `color`: lines and heads take it.
pub(crate) fn step_paint(look: &SequenceSettings, tone: &str) -> Option<String> {
    match look.step_color {
        StepColor::Neutral => None,
        StepColor::Source => Some(format!("s-{tone}")),
        StepColor::Text => Some(INK_CLASS.to_string()),
    }
}

/// The class of the colour of the primary text for a line; its rule is written into the pictures that use it.
pub(crate) const INK_CLASS: &str = "q-ink";

fn step_head_id(paint: Option<&str>) -> String {
    paint.map_or_else(|| "step-head".to_string(), |class| format!("step-head-{class}"))
}

/// The arrow heads of the steps of a sequence, one for each colour: sized in pixels, not by the width of the
/// line, with the point on the end of the line. The line itself stops under the head.
pub(crate) fn step_markers(paints: &[Option<String>], look: &SequenceSettings) -> String {
    let [length, height] = crate::looks::arrow_head(look);
    let mut markers = String::new();
    for (index, paint) in paints.iter().enumerate() {
        if paints[..index].contains(paint) {
            continue;
        }
        let colors = match paint {
            Some(class) => format!(r#"class="{class}" fill="currentcolor""#),
            None => r#"class="m-default""#.to_string(),
        };
        let _ = write!(
            markers,
            "\n    <marker id=\"{}\" markerUnits=\"userSpaceOnUse\" markerWidth=\"{l}\" markerHeight=\"{h}\" refX=\"{STEP_HEAD_UNDER}\" refY=\"{}\" orient=\"auto\"><polygon points=\"0 0, {l} {}, 0 {h}\" {colors}/></marker>",
            step_head_id(paint.as_deref()),
            number(height / 2.0),
            number(height / 2.0),
            l = number(length),
            h = number(height),
        );
    }
    markers
}

/// The line of a step runs this far under the base of its head, so no seam shows between them.
const STEP_HEAD_UNDER: f64 = 1.0;

/// `shared_end` — the relation's line ends where another line of its dash pattern ends, as the relations of a fan
/// into one node do: the dashes are counted from the target, so they fall on one another on the piece the lines share.
/// Otherwise they are counted from the source, as the line is drawn, and a fan out of one node matches by itself.
/// `typed` — the look of the relation's type: its line is drawn by it, in a sequence too.
pub(crate) fn render_edge(edge: &EdgeGeometry, gaps: &[[f64; 2]], step: Option<(&SequenceSettings, Option<&str>)>, shared_end: bool, typed: Option<&LineLook>, merged: &Merged) -> String {
    if let Some(typed) = typed {
        // The point of a head touches the border of a node; in a sequence it is the end of the step.
        let tip_gap = if step.is_some() { 0.0 } else { ARROW_TIP_GAP };
        let dash = step.map(|(look, _)| step_dash(edge.line, look)).unwrap_or_default();
        return render_typed_edge(edge, gaps, typed, shared_end, tip_gap, &dash, merged);
    }
    if let Some((look, paint)) = step {
        // A step of a sequence: its line stops at the base of its head, and the point of the head is the end.
        let points = &edge.points;
        let last = points.len() - 1;
        let piece = (points[last][0] - points[last - 1][0]).hypot(points[last][1] - points[last - 1][1]);
        let back = (crate::looks::arrow_head(look)[0] - STEP_HEAD_UNDER).min(piece / 2.0);
        let drawn = drawn_line(points, CORNER_RADIUS, [0.0, back], &edge.crossed);
        let colors = match paint {
            Some(class) => format!(r#"class="{class}{}{}" stroke="currentcolor" fill="none""#, edge.line.class(), type_list(&edge.lineage)),
            None => format!(r#"class="a-default{}{}""#, edge.line.class(), type_list(&edge.lineage)),
        };
        return format!(
            r#"<path {} d="{}" {colors} stroke-width="{}"{} marker-end="url(#{})"/>"#,
            edge_attributes(edge),
            stroke_path(&drawn.cut(points, [0.0, back], &[], &Merged::default())),
            number(look.step_width_pixels),
            step_dash(edge.line, look),
            step_head_id(paint)
        );
    }
    let (line_class, marker, _) = arrow_classes(&edge.variant);
    // The line stops under the base of its head, and the point of the head touches the border of the target.
    let backs = [0.0, plain_back(&edge.points)];
    let (flow, offset, path) = drawn_with_gaps(edge, gaps, backs, shared_end, merged);
    let head = if merged.heads[1] { String::new() } else { format!(r#" marker-end="url(#{marker})""#) };
    format!(
        r#"<path {}{flow} d="{path}" class="{line_class}{}{}" stroke-width="1.5"{offset}{head}/>"#,
        edge_attributes(edge),
        edge.line.class(),
        type_list(&edge.lineage)
    )
}

/// The dash of a dashed step of a sequence, as an attribute of its line: a style, so it wins over the dash of
/// `svg path.line-dashed`. None for another line, and none where the model keeps the dash of the style sheet.
pub(crate) fn step_dash(line: LineStyle, look: &SequenceSettings) -> String {
    let [dash, gap] = look.step_dash_pixels;
    match line == LineStyle::Dashed && look.step_dash_pixels != DASHED_RELATION {
        true => format!(r#" style="stroke-dasharray:{},{}""#, number(dash), number(gap)),
        false => String::new(),
    }
}

/// A band's line stops this far past the back of its head, pixels: the head covers its end, so no seam shows.
const BAND_HEAD_UNDER: f64 = 1.0;
/// A word of a signal stands inside a band at least this many sizes of its font wide; beside a narrower one.
const BAND_WORD_ROOM: f64 = 2.0;
/// The sample of a band in the legend is this much of the height of a swatch wide: its head as high as the swatch.
const LEGEND_BAND_SHARE: f64 = 1.0 / crate::looks::BAND_HEAD_ACROSS;
/// The bands of a picture in groups, a group drawn as one shape: a fan of bands of one type that leave one point or
/// enter one. Groups in the order of their first relation; a later group lies over an earlier one.
pub(crate) fn band_groups(edges: &[EdgeGeometry], bands: &[Option<&BandShape>]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for index in (0..edges.len()).filter(|&index| bands[index].is_some()) {
        let shares = |other: usize| edges[other].kind == edges[index].kind && [true, false].into_iter().any(|leaving| at_one_point(edges, index, other, leaving));
        let mut joined = vec![index];
        groups.retain(|group| match group.iter().any(|&other| shares(other)) {
            true => {
                joined.extend(group);
                false
            }
            false => true,
        });
        joined.sort_unstable();
        groups.push(joined);
    }
    groups.sort_by_key(|group| group[0]);
    // A group whose band another group's band crosses at its head goes after it: the crossing band passes under the
    // head's join, and the head does not read cut off. Moves that would go round a cycle are not made.
    let crosses_head = |under: &[usize], over: &[usize]| under.iter().any(|&banded| over.iter().any(|&other| crosses_at_head(edges, bands, banded, other)));
    for _ in 0..groups.len() {
        let late = (0..groups.len()).find_map(|first| {
            let last = (first + 1..groups.len()).rev().find(|&later| crosses_head(&groups[first], &groups[later]))?;
            // Not past a group whose head it crosses itself: that one stays after it.
            (!(first + 1..=last).any(|passed| crosses_head(&groups[passed], &groups[first]))).then_some((first, last))
        });
        let Some((first, last)) = late else { break };
        let group = groups.remove(first);
        groups.insert(last, group);
    }
    groups
}

/// Whether a piece of the band `other` crosses the last piece of the band `banded` within the room of its head: from
/// its end to the back of its head and half `other`'s width beyond.
fn crosses_at_head(edges: &[EdgeGeometry], bands: &[Option<&BandShape>], banded: usize, other: usize) -> bool {
    let (Some(band), Some(crossing)) = (bands[banded], bands[other]) else { return false };
    let points = &edges[banded].points;
    if band.head.is_none() || points.len() < 2 || banded == other {
        return false;
    }
    let (end, before) = (points[points.len() - 1], points[points.len() - 2]);
    let horizontal = (end[1] - before[1]).abs() < 0.5;
    let room = crate::looks::band_head_back(band) + crossing.half_extent();
    let (along, line) = if horizontal { (0, end[1]) } else { (1, end[0]) };
    let toward = if before[along] < end[along] { -1.0 } else { 1.0 };
    let (low, high) = {
        let far = end[along] + toward * room.min((end[along] - before[along]).abs());
        (end[along].min(far), end[along].max(far))
    };
    edges[other].points.windows(2).any(|pair| {
        let (a, b) = (pair[0], pair[1]);
        let across = if horizontal { (a[0] - b[0]).abs() < 0.5 } else { (a[1] - b[1]).abs() < 0.5 };
        let at = a[along];
        let (span_low, span_high) = if horizontal { (a[1].min(b[1]), a[1].max(b[1])) } else { (a[0].min(b[0]), a[0].max(b[0])) };
        across && low < at && at < high && span_low < line && line < span_high
    })
}

/// A group of bands: the shadow of each solid band, when `shadow` gives its layers and the number of the group, then
/// the outline pass of them all — lines, then heads — and the fill pass, band by band. The outline of every band lies
/// under the fill of every other: a fan is one shape with one outline around it. The hover draws the lit members of a
/// group again over it, their parts in this order, and takes the relation of a part in the colour of the canvas from
/// the part just after it — the fill of the same piece —: every pass keeps the two together.
pub(crate) fn render_band_group(
    members: &[usize],
    edges: &[EdgeGeometry],
    bands: &[Option<&BandShape>],
    typed: &[Option<LineLook>],
    merged: &[Merged],
    shadow: Option<(&[[f64; 4]], usize)>,
) -> String {
    // The outlines of the lines, the outlines of the heads, then each band over the canvas: its fill never lies over
    // the fill of another band of the group, so a fill that lets the canvas through is as deep on a shared trunk.
    // Every head's outline lies under every fill, its own band's too: no outline parts a head from its body, after a
    // turn or straight alike. The routing keeps the back of a head off the band that turns into its last piece.
    let mut passes: [String; 3] = Default::default();
    let mut casts = String::new();
    let mut reach: Option<Area> = None;
    for &index in members {
        let (edge, band) = (&edges[index], bands[index].expect("a band"));
        let kind = typed[index].as_ref().map_or("", |look| look.kind.as_str());
        let mut classes = band_classes(kind, edge.line);
        classes[0] += &type_list(&edge.lineage);
        let merged = merged.get(index).cloned().unwrap_or_default();
        let parts = render_band_parts(edge, band, &edge_attributes(edge), classes, &merged);
        passes[0].push_str(&parts[0]);
        passes[1].push_str(&parts[1]);
        passes[2].push_str(&parts[2..].concat());
        // A dashed or dotted band is one not there yet: it casts no shadow, as such a node.
        if shadow.is_some() && edge.line == LineStyle::Solid {
            casts.push_str(&render_band_parts(edge, band, "", [""; 6], &merged)[..2].concat());
            let margin = band.half_extent().max(band.head_half_extent());
            for &[x, y] in &edge.points {
                let point = [x - margin, y - margin, x + margin, y + margin];
                reach = Some(reach.map_or(point, |[left, top, right, bottom]| [left.min(point[0]), top.min(point[1]), right.max(point[2]), bottom.max(point[3])]));
            }
        }
    }
    let shadow = match (shadow, reach) {
        (Some((layers, number)), Some(area)) => {
            let id = format!("band-shadow-{number}");
            format!(r#"{}<g class="band-shadow" filter="url(#{id})">{casts}</g>"#, band_shadow_filter(&id, layers, area))
        }
        _ => String::new(),
    };
    format!(r#"<g class="band">{shadow}{}</g>"#, passes.concat())
}

/// The filter of the shadow of a group of bands: the layers of the shadow of a node, its region the rectangle `area`
/// around the group with room for three blurs and the offset of every layer — in pixels of the picture, as a band
/// may be long and thin.
fn band_shadow_filter(id: &str, layers: &[[f64; 4]], area: Area) -> String {
    let reach = layers.iter().map(|&[_, blur, right, down]| 3.0 * blur + right.abs().max(down.abs())).fold(0.0, f64::max);
    let [left, top, right, bottom] = area;
    format!(
        r#"<filter id="{id}" filterUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}" color-interpolation-filters="sRGB">{}</filter>"#,
        number(left - reach),
        number(top - reach),
        number(right - left + 2.0 * reach),
        number(bottom - top + 2.0 * reach),
        shadow_layers(layers)
    )
}

/// The classes of the six parts of a band of `kind`: the outline takes the line of the relation.
pub(crate) fn band_classes(kind: &str, line: LineStyle) -> [String; 6] {
    [format!("l-{kind}{}", line.class()), format!("bh-{kind}"), "bu".into(), format!("bf-{kind}"), "buh".into(), format!("bhf-{kind}")]
}

/// The six parts of a band, in the order they are drawn: the outline of its line and of its head; its line in the
/// colour of the canvas and in its fill, then its head the same way — so that a fill that lets the canvas through, as
/// the fill of a node does in the dark theme, shows neither the outline nor what lies under the band, nor the end of
/// the line under the head. Each part
/// takes its class of `classes`, none for an empty one; the parts in the colour of the canvas carry no attributes of
/// the relation. The line starts flush at the border of the source and stops under the back of the head; the point
/// of the head touches the border of the target with its outline. Its widths are styles of their own: the hover does
/// not thin a band as it thins a line. `attributes` — those of the relation. A stretch that a band of its look drawn
/// before it draws already (`merged`) is cut out of its outline alone, the whole line kept in `data-flow-d` for the
/// hover: the outlines of bands that run on one line are drawn once, their antialiased edges not laid twice, and the
/// fills, each over the canvas, stand as before.
pub(crate) fn render_band_parts<T: AsRef<str>>(edge: &EdgeGeometry, band: &BandShape, attributes: &str, classes: [T; 6], merged: &Merged) -> [String; 6] {
    let (body, head) = band_body(&edge.points, band);
    let back = band_back(&edge.points, &body);
    // A band's head is placed square on its last piece, and the corner before it ends its curve at the back of the
    // head, the tail of its curve aside (`band_line`). A body whose cut still falls on that tail ends square to the
    // head — its curve stops at the back of the head and runs on straight under it —, so its end lies wholly under the
    // head and hides the outline of the head's back across the whole band.
    let drawn = band_line(&edge.points, band);
    let last = edge.points.len() - 1;
    let piece = (edge.points[last][0] - edge.points[last - 1][0]).hypot(edge.points[last][1] - edge.points[last - 1][1]);
    let plane = (band_head_back(band) - BAND_OUTLINE).min(piece);
    let ends_in_curve = head.is_some() && plane > back && matches!(drawn.cut(&edge.points, [0.0, back], &[], &Merged::default()).last().and_then(|part| part.last()), Some(Stroke::Curve(_)));
    // The body to the back of the head, or under it past a turn; `merged` cut out of it.
    let body_strokes = |merged: &Merged| {
        let mut strokes = drawn.cut(&edge.points, [0.0, if ends_in_curve { plane } else { back }], &[], merged);
        // A cut end is drawn by the band before it: nothing to run on under the head.
        if ends_in_curve && !merged.heads[1] {
            let direction = unit(edge.points[last - 1], edge.points[last]);
            if let Some(&stroke) = strokes.last().and_then(|part| part.last()) {
                let from = stroke.end();
                let end = [from[0] + direction[0] * (plane - back), from[1] + direction[1] * (plane - back)];
                let part = strokes.last_mut().expect("a part");
                match stroke {
                    // The cut at the back of the head fell on the straight end: it goes on.
                    Stroke::Straight([start, _]) => *part.last_mut().expect("a stroke") = Stroke::Straight([start, end]),
                    Stroke::Curve(_) => part.push(Stroke::Straight([from, end])),
                }
            }
        }
        strokes
    };
    let path = stroke_path(&body_strokes(&Merged::default()));
    let (outline, flow) = match merged.cuts.is_empty() {
        true => (path.clone(), String::new()),
        false => (stroke_path(&body_strokes(merged)), format!(r#" data-flow-d="{path}""#)),
    };
    let attributes = if attributes.is_empty() { String::new() } else { format!(" {attributes}") };
    let class = |part: usize| match classes[part].as_ref() {
        "" => String::new(),
        class => format!(r#" class="{class}""#),
    };
    let line = |part: usize, path: &str, width: f64, attributes: &str| {
        format!(r#"<path{attributes} d="{path}"{} style="stroke-width:{}"/>"#, class(part), number(width))
    };
    let head = |part: usize, outline: bool, attributes: &str| match &head {
        Some(head) => {
            let stroke = if outline { format!(r#" style="stroke-width:{}""#, number(2.0 * BAND_OUTLINE / head.scale)) } else { String::new() };
            format!(r#"<{}{attributes} {}{}{stroke}/>"#, head.element, head.shape, class(part))
        }
        None => String::new(),
    };
    [
        line(0, &outline, band.outer_width(), &format!("{attributes}{flow}")),
        head(1, true, &attributes),
        line(2, &path, band.width, ""),
        line(3, &path, band.width, &attributes),
        head(4, false, ""),
        head(5, false, &attributes),
    ]
}

/// The head of a band as it is drawn: a polygon of the shape of the catalogue, or its path moved into place by a
/// transform; `scale` — the pixels of a unit of its outline.
struct BandHead {
    element: &'static str,
    shape: String,
    scale: f64,
}

/// The line of a band from its source to under the back of its head, and the head at the end.
fn band_body(points: &[[f64; 2]], band: &BandShape) -> (Vec<[f64; 2]>, Option<BandHead>) {
    let mut body = points.to_vec();
    let last = body.len() - 1;
    let (end, before) = (body[last], body[last - 1]);
    let piece = (end[0] - before[0]).hypot(end[1] - before[1]);
    let Some(shape) = band.head.as_ref().filter(|_| piece > 0.0) else { return (body, None) };
    let direction = [(end[0] - before[0]) / piece, (end[1] - before[1]) / piece];
    let at = |back: f64| moved_back(end, before, piece, back);
    // The outline of the point reaches the border of the target, as the point of a line's head does.
    let tip_back = ARROW_TIP_GAP + BAND_OUTLINE;
    let back = (tip_back + band.head_length() - BAND_HEAD_UNDER).min((piece - TYPED_LINE_REST).max(piece / 2.0));
    body[last] = at(back);
    let tip = at(tip_back);
    let (unit, unit_across) = (band.head_unit(), band.head_unit_across());
    let across = [-direction[1], direction[0]];
    let place = |[u, v]: [f64; 2]| {
        let (along, side) = ((u - shape.length) * unit, (v - shape.width / 2.0) * unit_across);
        [tip[0] + direction[0] * along + across[0] * side, tip[1] + direction[1] * along + across[1] * side]
    };
    let head = match polygon_points(&shape.path) {
        Some(corners) => BandHead {
            element: "polygon",
            shape: format!(
                r#"points="{}""#,
                corners.into_iter().map(|corner| {
                    let [x, y] = place(corner);
                    format!("{},{}", number(x), number(y))
                }).collect::<Vec<_>>().join(" ")
            ),
            scale: 1.0,
        },
        None => {
            let origin = place([0.0, 0.0]);
            BandHead {
                element: "path",
                shape: format!(
                    r#"d="{}" transform="matrix({} {} {} {} {} {})""#,
                    shape.path,
                    number4(direction[0] * unit),
                    number4(direction[1] * unit),
                    number4(across[0] * unit_across),
                    number4(across[1] * unit_across),
                    number(origin[0]),
                    number(origin[1])
                ),
                scale: unit,
            }
        }
    };
    (body, Some(head))
}

/// Every head a line draws, as the room of the labels sees it: the corners of its shape in the picture — of a shape of
/// straight pieces its own corners, of any other its box — and how far its stroke reaches past them, pixels. A band's
/// head by its shape, its outline the reach; a typed line's at each end that draws one, a line without a type the
/// arrow of every relation at its target — the point `ARROW_TIP_GAP` short of the end, as `cut_under_heads` and the
/// marker place it.
pub(crate) fn head_shapes(edge: &EdgeGeometry, typed: Option<&LineLook>, band: Option<&BandShape>) -> Vec<(Vec<[f64; 2]>, f64)> {
    let points = &edge.points;
    let Some(last) = points.len().checked_sub(1).filter(|&last| last > 0) else { return Vec::new() };
    // The corners of a head drawn in a box `length` by `width` along `path`, its point at `tip` and toward `direction`,
    // `units` the pixels of a unit along and across.
    let placed = |head: &Head, tip: [f64; 2], direction: [f64; 2], [along, across]: [f64; 2]| -> Vec<[f64; 2]> {
        let normal = [-direction[1], direction[0]];
        let box_corners = || vec![[0.0, 0.0], [head.length, 0.0], [head.length, head.width], [0.0, head.width]];
        polygon_points(&head.path).unwrap_or_else(box_corners).into_iter().map(|[u, v]| {
            let (ahead, side) = ((u - head.length) * along, (v - head.width / 2.0) * across);
            [tip[0] + direction[0] * ahead + normal[0] * side, tip[1] + direction[1] * ahead + normal[1] * side]
        })
        .collect()
    };
    let end_of = |side: usize| if side == 0 { (points[0], points[1]) } else { (points[last], points[last - 1]) };
    let at = |side: usize, back: f64| {
        let (end, before) = end_of(side);
        let piece = (end[0] - before[0]).hypot(end[1] - before[1]);
        (piece > 0.0).then(|| (moved_back(end, before, piece, back), unit(before, end)))
    };
    if let Some(band) = band {
        let shape = band.head.as_ref();
        return shape
            .zip(at(1, ARROW_TIP_GAP + BAND_OUTLINE))
            .map(|(shape, (tip, direction))| (placed(shape, tip, direction, [band.head_unit(), band.head_unit_across()]), BAND_OUTLINE))
            .into_iter()
            .collect();
    }
    let (heads, width) = match typed {
        Some(look) => ([look.start.clone(), look.end.clone()], look.width),
        None => ([None, crate::looks::head(crate::looks::DEFAULT_END)], crate::looks::RELATION_WIDTH),
    };
    heads
        .iter()
        .enumerate()
        .filter_map(|(side, head)| {
            let head = head.as_ref().filter(|head| head.drawn())?;
            let (tip, direction) = at(side, ARROW_TIP_GAP)?;
            Some((placed(head, tip, direction, [width, width]), head.bleed() * width))
        })
        .collect()
}

/// The corners of a path of straight pieces alone — `M`, `L` and `Z` —, none for a path with curves.
fn polygon_points(path: &str) -> Option<Vec<[f64; 2]>> {
    let mut numbers = Vec::new();
    for token in path.replace(['M', 'L'], " ").replace('Z', " ").split_whitespace() {
        numbers.push(token.parse::<f64>().ok()?);
    }
    let curved = path.chars().any(|character| character.is_ascii_alphabetic() && !"MLZ".contains(character));
    (!curved && numbers.len() >= 6 && numbers.len() % 2 == 0).then(|| numbers.chunks(2).map(|pair| [pair[0], pair[1]]).collect())
}

/// Where the word of a dot on a band stands on piece `index`: inside the band, level with the dot and behind it, on
/// a piece across when the band is wide enough for the word; else beside the band, clear of its outline — under it
/// or to its right, over it or to its left for a word that rides back. `aside` — from the dot to the middle of the
/// word beside a line.
fn band_word_place(band: &BandShape, points: &[[f64; 2]], index: usize, aside: f64, back: bool) -> [f64; 2] {
    let across = points[index][1] == points[index + 1][1];
    let half = band.half_extent();
    if across && band.width >= BAND_WORD_ROOM * SIGNAL_WORD_FONT {
        let ahead = if points[index + 1][0] > points[index][0] { 1.0 } else { -1.0 };
        let behind = if back { ahead } else { -ahead };
        return [behind * aside, SIGNAL_WORD_LEVEL];
    }
    match (across, back) {
        (true, false) => [0.0, half + SIGNAL_WORD_BELOW],
        (true, true) => [0.0, SIGNAL_WORD_ABOVE - half],
        (false, false) => [half + aside, SIGNAL_WORD_LEVEL],
        (false, true) => [-half - aside, SIGNAL_WORD_LEVEL],
    }
}

/// The label of a band stands inside it: its middle on a piece of the band, along the piece.
pub(crate) fn label_inside_band(edge: &EdgeGeometry, band: &BandShape) -> bool {
    let Some(label) = &edge.label else { return false };
    let text_box = &label.text_box;
    let middle = [text_box.x + text_box.width / 2.0, text_box.y + text_box.height / 2.0];
    // The box comes rounded at both corners: its text may measure a hundredth over the band.
    text::edge_label_text_height(text_box.height) <= band.width + crate::pixels::EPSILON
        && edge.points.windows(2).any(|pair| {
            let ([x0, y0], [x1, y1]) = (pair[0], pair[1]);
            y0 == y1 && (middle[1] - y0).abs() <= text_box.height / 2.0 && middle[0] >= x0.min(x1) && middle[0] <= x0.max(x1)
        })
}

/// The band of a legend sample: the band of the type made as high as a swatch, head included.
pub(crate) fn legend_band(look: &LineLook) -> BandShape {
    let band = look.band.clone().expect("a band");
    BandShape { width: band.width.min(text::LEGEND_SWATCH_HEIGHT * LEGEND_BAND_SHARE), ..band }
}

/// A relation of no nodes along `points`, drawn as the legend sample of a type.
pub(crate) fn legend_band_edge(points: [[f64; 2]; 2]) -> EdgeGeometry {
    EdgeGeometry {
        lineage: Vec::new(),
        id: String::new(),
        from: String::new(),
        to: String::new(),
        variant: String::new(),
        line: LineStyle::Solid,
        points: points.to_vec(),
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

/// A line cut under a long head keeps this much of its last piece, pixels: the head stands whole at the border, the
/// corner before it grows sharper.
const TYPED_LINE_REST: f64 = 1.0;

/// Moves the ends of a line back under its heads: each end with a head stops as far from its point as the head cuts
/// the line, the point standing `tip_gap` off the end. A piece gives half of itself, more to a head longer than that,
/// so the head stands at the border and is read there. Returns how far each end moved, the start and the end.
pub(crate) fn cut_under_heads(points: &mut [[f64; 2]], look: &LineLook, tip_gap: f64) -> [f64; 2] {
    let mut backs = [0.0; 2];
    let last = points.len() - 1;
    for (side, (end, before)) in [(0, 1), (last, last - 1)].into_iter().enumerate() {
        let Some(head) = [&look.start, &look.end][side] else { continue };
        let ([x, y], [before_x, before_y]) = (points[end], points[before]);
        let piece = (x - before_x).hypot(y - before_y);
        if piece > 0.0 {
            backs[side] = (tip_gap + head.cut * look.width).min((piece - TYPED_LINE_REST).max(piece / 2.0));
            points[end] = moved_back([x, y], [before_x, before_y], piece, backs[side]);
        }
    }
    backs
}

/// A relation of a type with a relation look: the line in the type's class — its colour per theme —, its width and
/// line, and the heads of the type as markers at both ends. `dash` — the dash of a step of a sequence (`step_dash`).
fn render_typed_edge(edge: &EdgeGeometry, gaps: &[[f64; 2]], look: &LineLook, shared_end: bool, tip_gap: f64, dash: &str, merged: &Merged) -> String {
    let mut points = edge.points.clone();
    let backs = cut_under_heads(&mut points, look, tip_gap);
    let (flow, offset, path) = drawn_with_gaps(edge, gaps, backs, shared_end, merged);
    let heads = LineLook { start: look.start.clone().filter(|_| !merged.heads[0]), end: look.end.clone().filter(|_| !merged.heads[1]), ..look.clone() };
    format!(
        r#"<path {}{flow} d="{path}" class="l-{}{}{}" stroke-width="{}"{dash}{offset}{}/>"#,
        edge_attributes(edge),
        look.kind,
        edge.line.class(),
        type_list(&edge.lineage),
        number(look.width),
        head_markers(&heads)
    )
}

/// A stretch cut out of a drawn line: from and to, each a stroke and the share of it.
type StrokeCut = ((usize, f64), (usize, f64));

/// How near two drawn points stand to be one, pixels: lines that merge are laid through the same points.
const SAME_POINT: f64 = 1e-6;

/// The stretches of a line that a line of the same look drawn before it draws already, cut out of its path, so that
/// lines that merge are drawn as one line of the standard width however many run there; and whether its head at the
/// start and at the end is drawn already by such a line ending at the same point the same way.
#[derive(Debug, Clone, Default)]
pub(crate) struct Merged {
    cuts: Vec<StrokeCut>,
    heads: [bool; 2],
}

/// What makes two lines look the same where they coincide: their classes, width, dash and heads.
/// The look a line is drawn with, as a key: two lines of one key merge. A typed line is keyed by what it is drawn with —
/// its colours in the two themes (`colours`), its line, width and heads —, not by its type's name: types of one drawn
/// look, as the looks written on relations of nodes of other types make, merge as one type does. A band keeps its
/// type, its fill being the type's own.
fn look_key(edge: &EdgeGeometry, typed: Option<&LineLook>, colours: Option<&[String; 2]>) -> String {
    let head = |head: &Option<crate::looks::Head>| head.as_ref().map_or(String::new(), |head| head.name.clone());
    match typed {
        Some(look) if look.band.is_none() && colours.is_some() => {
            let [light, dark] = colours.expect("colours");
            format!("c-{light}|{dark}{}|{}|{}>{}", edge.line.class(), number(look.width), head(&look.start), head(&look.end))
        }
        Some(look) => format!("l-{}{}{}|{}|{}", look.kind, edge.line.class(), type_list(&edge.lineage), number(look.width), head_markers(look)),
        None => {
            let (line_class, marker, _) = arrow_classes(&edge.variant);
            format!("{line_class}{}{}|{marker}", edge.line.class(), type_list(&edge.lineage))
        }
    }
}

/// The drawn strokes of a line outside a sequence, as `render_edge` lays them.
fn drawn_strokes(edge: &EdgeGeometry, typed: Option<&LineLook>) -> Vec<Stroke> {
    let backs = match typed {
        Some(look) => cut_under_heads(&mut edge.points.clone(), look, ARROW_TIP_GAP),
        None => [0.0, plain_back(&edge.points)],
    };
    drawn_line(&edge.points, CORNER_RADIUS, backs, &edge.crossed).strokes.into_iter().map(|(stroke, _)| stroke).collect()
}

/// The share of straight stroke `own` that straight stroke `other` lies along: from and to; None — they part.
fn straight_overlap(own: [[f64; 2]; 2], other: [[f64; 2]; 2]) -> Option<(f64, f64)> {
    let [a, b] = own;
    let axis = [b[0] - a[0], b[1] - a[1]];
    let square = axis[0] * axis[0] + axis[1] * axis[1];
    let off_line = |point: [f64; 2]| ((point[0] - a[0]) * axis[1] - (point[1] - a[1]) * axis[0]).abs() / square.sqrt();
    if square == 0.0 || off_line(other[0]) > SAME_POINT || off_line(other[1]) > SAME_POINT {
        return None;
    }
    let share = |point: [f64; 2]| ((point[0] - a[0]) * axis[0] + (point[1] - a[1]) * axis[1]) / square;
    let (first, second) = (share(other[0]), share(other[1]));
    let (low, high) = (first.min(second).max(0.0), first.max(second).min(1.0));
    (high - low > SAME_POINT / square.sqrt()).then_some((low, high))
}

/// Whether two curves are one, laid either way.
fn same_curve(own: &[[f64; 2]; 4], other: &[[f64; 2]; 4]) -> bool {
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= SAME_POINT && (a[1] - b[1]).abs() <= SAME_POINT;
    (0..4).all(|index| near(own[index], other[index])) || (0..4).all(|index| near(own[index], other[3 - index]))
}

/// `Merged` of every line, in the order the lines are drawn: a stretch of a line that a line of the same look drawn
/// before it lies along — a straight piece along a straight piece, a curve on the same curve — is cut out of it. A
/// stretch that reaches an end of the line is cut only where such a line ends at that point the same way: its head
/// then stands for both, and the later line draws none there. A band — `bands` gives its shape — merges by the
/// strokes it is drawn with, its corners of its own radius; its outline alone is cut (`render_band_parts`). The steps
/// of a sequence merge nothing.
pub(crate) fn merged_stretches(
    edges: &[EdgeGeometry],
    typed: &[Option<LineLook>],
    bands: &[Option<&BandShape>],
    colours: &[Option<[String; 2]>],
) -> Vec<Merged> {
    let mut merged = vec![Merged::default(); edges.len()];
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= SAME_POINT && (a[1] - b[1]).abs() <= SAME_POINT;
    // The lines drawn so far: look, strokes, and each end — its point and the way the line leaves it.
    let mut before: Vec<(String, Vec<Stroke>, [([f64; 2], [f64; 2]); 2])> = Vec::new();
    for (index, edge) in edges.iter().enumerate().filter(|&(_, edge)| edge.points.len() >= 2) {
        let key = look_key(edge, typed[index].as_ref(), colours.get(index).and_then(Option::as_ref));
        let strokes = match bands.get(index).copied().flatten() {
            Some(band) => band_line(&edge.points, band).strokes.into_iter().map(|(stroke, _)| stroke).collect(),
            None => drawn_strokes(edge, typed[index].as_ref()),
        };
        let points = &edge.points;
        let last = points.len() - 1;
        let ends = [(points[0], unit(points[0], points[1])), (points[last], unit(points[last], points[last - 1]))];
        let mut cuts = Vec::new();
        for (_, others, other_ends) in before.iter().filter(|(other, ..)| *other == key) {
            for (at, stroke) in strokes.iter().enumerate() {
                for other in others {
                    let share = match (stroke, other) {
                        (Stroke::Straight(own), Stroke::Straight(laid)) => straight_overlap(*own, *laid),
                        (Stroke::Curve(own), Stroke::Curve(laid)) if same_curve(own, laid) => Some((0.0, 1.0)),
                        _ => None,
                    };
                    let Some((low, high)) = share else { continue };
                    let reaches = [at == 0 && low == 0.0, at == strokes.len() - 1 && high == 1.0];
                    let same_end = |end: usize| near(ends[end].0, other_ends[end].0) && near(ends[end].1, other_ends[end].1);
                    if (0..2).any(|end| reaches[end] && !same_end(end)) {
                        continue;
                    }
                    for end in (0..2).filter(|&end| reaches[end]) {
                        merged[index].heads[end] = true;
                    }
                    cuts.push(((at, low), (at, high)));
                }
            }
        }
        merged[index].cuts = cuts;
        before.push((key, strokes, ends));
    }
    merged
}

/// The end of a line moved `back` toward the point `before` it, along its last piece, `piece` long.
fn moved_back(end: [f64; 2], before: [f64; 2], piece: f64, back: f64) -> [f64; 2] {
    [end[0] - (end[0] - before[0]) / piece * back, end[1] - (end[1] - before[1]) / piece * back]
}

/// A line drawn with its corners laid on the whole of it, then its ends cut `backs` under its heads and its crossing
/// `gaps` cut out (`DrawnLine::cut`): two attributes and its path. A line cut by crossing gaps keeps its whole path
/// in data-flow-d: the hover animation runs along it as one line. With `shared_end` the dashes are counted from the
/// target: the pattern starts so that a whole period ends at the point of the head. The dashes start anew on every
/// part between crossing gaps, so the offset is that of the last part, the one at the target.
fn drawn_with_gaps(edge: &EdgeGeometry, gaps: &[[f64; 2]], backs: [f64; 2], shared_end: bool, merged: &Merged) -> (String, String, String) {
    let drawn = drawn_line(&edge.points, CORNER_RADIUS, backs, &edge.crossed);
    let parts = drawn.cut(&edge.points, backs, gaps, merged);
    let flow = if gaps.is_empty() && merged.cuts.is_empty() {
        String::new()
    } else {
        format!(r#" data-flow-d="{}""#, stroke_path(&[drawn.strokes.iter().map(|(stroke, _)| *stroke).collect()]))
    };
    let offset = match dash_period(edge) {
        Some(period) if shared_end => {
            let tail = parts.last().map_or(0.0, |part| part.iter().map(Stroke::length).sum::<f64>()) + backs[1];
            match number((period - tail.rem_euclid(period)).rem_euclid(period)).as_str() {
                "0" => String::new(),
                offset => format!(r#" stroke-dashoffset="{offset}""#),
            }
        }
        _ => String::new(),
    };
    (flow, offset, stroke_path(&parts))
}

/// The marker attributes of the heads of a look.
pub(crate) fn head_markers(look: &LineLook) -> String {
    let marker = |name: &str, head: &Option<Head>| {
        head.as_ref().map(|head| format!(r#" {name}="url(#{})""#, head.marker_id(&look.kind))).unwrap_or_default()
    };
    marker("marker-start", &look.start) + &marker("marker-end", &look.end)
}

/// The markers of every head the looks use, each once for its type.
pub(crate) fn typed_markers<'a>(looks: impl Iterator<Item = &'a LineLook>) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut markers = String::new();
    for look in looks {
        for head in [&look.start, &look.end].into_iter().flatten() {
            if seen.insert(head.marker_id(&look.kind)) {
                let _ = write!(markers, "\n    {}", head.marker(&look.kind));
            }
        }
    }
    markers
}

/// The length after which a relation's dash pattern repeats; none for a solid line. The line style of the spec
/// outweighs the dashes of the security look.
fn dash_period(edge: &EdgeGeometry) -> Option<f64> {
    match edge.line {
        LineStyle::Solid if arrow_classes(&edge.variant).0 == "a-security" => Some(SECURITY_RELATION[0] + SECURITY_RELATION[1]),
        line => line_dash_period(line),
    }
}

/// For every relation: its line ends where the line of another relation of the same dash pattern ends.
pub(crate) fn shared_dashed_ends(edges: &[EdgeGeometry]) -> Vec<bool> {
    edges
        .iter()
        .enumerate()
        .map(|(index, edge)| {
            dash_period(edge).is_some()
                && (0..edges.len()).any(|other| other != index && dash_period(&edges[other]) == dash_period(edge) && at_one_point(edges, index, other, false))
        })
        .collect()
}

/// The bundle of a picture, read from the points alone: whether two lines leave one point (`leaving`) or enter one.
pub(crate) fn at_one_point(edges: &[EdgeGeometry], first: usize, second: usize, leaving: bool) -> bool {
    let end = |edge: &EdgeGeometry| if leaving { edge.points.first().copied() } else { edge.points.last().copied() };
    end(&edges[first]) == end(&edges[second])
}

/// The round of the signals of a sequence. The steps take their turns in their order: the dot of a step leaves
/// at the moment the dot of the step before arrives, and a step with a reply gets a second turn right after its
/// own, for the dot that rides back. A turn lasts the slot of the model, longer on a long step: a dot rides no
/// faster than the model lets it.
///
/// A new dot leaves the first step every interval of the model, so several dots are on their way at once, each
/// on a step of its own: the dots of a step leave one interval apart, the first of them when the first dot of
/// the picture reaches the step. An interval is longer than the longest stay of a dot on an arrow — its ride, and
/// the ride back of a reply —, so two dots never share an arrow: an interval that is not is raised to the next
/// multiple of the slot above that stay. A chain shorter than the interval starts anew after its last turn and
/// a pause, and so does every chain when the interval of the model is 0: one dot at a time.
/// For every step: when its dot leaves and how long it rides, seconds; and the period all the dots share.
pub(crate) fn signal_round(edges: &[EdgeGeometry], look: &SequenceSettings) -> (Vec<[f64; 2]>, f64) {
    let hundredths = |seconds: f64| (seconds * 100.0).round() / 100.0;
    let mut clock = 0.0;
    let mut turns = Vec::with_capacity(edges.len());
    for edge in edges {
        let slot = hundredths(look.signal_slot_seconds.max(signal_length(&edge.points) / look.signal_fastest_pixels_per_second));
        turns.push([clock, slot]);
        clock = hundredths(clock + slot * if edge.reply.is_some() { 2.0 } else { 1.0 });
    }
    let chain = hundredths(clock + look.signal_round_pause_seconds);
    let (interval, slot) = (look.signal_interval_seconds, look.signal_slot_seconds);
    if interval <= 0.0 {
        return (turns, chain);
    }
    let stay = |(turn, edge): (&[f64; 2], &EdgeGeometry)| turn[1] * if edge.reply.is_some() { 2.0 } else { 1.0 };
    let longest = turns.iter().zip(edges).map(stay).fold(0.0, f64::max);
    let interval = if longest < interval { interval } else { ((longest / slot).floor() + 1.0) * slot };
    (turns, hundredths(interval.min(chain)))
}

/// The signals of one step of a round: one dot from the source in its turn and, for a step with a reply, one
/// dot back in the turn after. Every dot is a group on the clock of the round; a step with a list of words has
/// a group for each word, and they take the rounds one after another. `waves` — a new dot leaves the first step
/// every period: a dot of a step far down the chain first leaves when the first dot of the picture reaches it.
pub(crate) fn render_round_signal(edge: &EdgeGeometry, tones: [&str; 2], turn: [f64; 2], period: f64, waves: bool) -> [String; 2] {
    let [start, slot] = turn;
    let length = signal_length(&edge.points);
    let path = edge_path(edge);
    let points = SignalLine { points: &edge.points, hook: edge.from == edge.to, band: None };
    // One unit of the path is what a dot would ride in a period: the ride takes the slot.
    let spacing = length * period / slot;
    let phase = |start: f64| if waves { -start / period } else { 1.0 - start / period };
    let forward = edge.signal.as_ref().map_or(&[][..], SignalWords::words);
    let [mut dots, mut words] = signal_dots(&path, points, length, tones[0], forward, false, phase(start), spacing, period, true);
    if let Some(reply) = &edge.reply {
        let [back_dots, back_words] = signal_dots(&path, points, length, tones[1], reply.words(), true, phase(start + slot), spacing, period, true);
        dots += &back_dots;
        words += &back_words;
    }
    [dots, words]
}

/// Signals of one relation: dots from the source and, for a relation with a reply, dots back from the target.
/// `tones` — the colour classes of the source and of the target; `rhythm` — the distance between two dots of the
/// relation and its phase, a share of the period, that keeps the relations from starting together.
/// The dots of the relation, and apart from them the words of the dots: the words are drawn in a layer above the
/// relation labels, so the plate of a label does not hide a word that passes it.
/// `band` — the band the relation is drawn as: the words keep off its outline.
pub(crate) fn render_signal(edge: &EdgeGeometry, tones: [&str; 2], rhythm: SignalRhythm, settings: &RenderSettings, band: Option<&BandShape>) -> [String; 2] {
    let SignalRhythm { spacing, phase } = rhythm;
    let length = signal_length(&edge.points);
    let period = spacing / settings.signal_speed_pixels_per_second;
    let path = edge_path(edge);
    let forward = edge.signal.as_ref().map_or(&[][..], SignalWords::words);
    // A relation of a node to itself is the hook of a sequence.
    let points = SignalLine { points: &edge.points, hook: edge.from == edge.to, band };
    let [mut dots, mut words] = signal_dots(&path, points, length, tones[0], forward, false, phase, spacing, period, false);
    if let Some(reply) = &edge.reply {
        // Half a period apart from the forward dots: the two streams do not leave the ends together.
        let phase = (phase + 0.5).fract();
        let [back_dots, back_words] = signal_dots(&path, points, length, tones[1], reply.words(), true, phase, spacing, period, false);
        dots += &back_dots;
        words += &back_words;
    }
    [dots, words]
}

/// Length of a line along its pieces, in pixels.
fn signal_length(points: &[[f64; 2]]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs() + (pair[1][1] - pair[0][1]).abs())
        .sum()
}

/// Rhythm of the dots of one relation: the distance between two of them, in pixels, and the phase, a share of
/// the period.
#[derive(Clone, Copy)]
pub(crate) struct SignalRhythm {
    spacing: f64,
    phase: f64,
}

/// Rhythm of the dots of every relation. The speed is one for the picture; the spacing is the relation's own.
///   * A line shorter than the spacing would stand empty most of the time: its dots leave closer, so that the
///     line is empty for no longer than a dot needs to cross the pause.
///   * Relations that leave one point, or enter one, share a trunk, and the trunk carries the dots of them all:
///     the dots of such a bundle leave more rarely, the more of them the more rarely, with one spacing for the
///     bundle. They take the phase of the first of them and split the period evenly — measured from the shared
///     point — so their dots and words do not ride the trunk on top of each other.
///   * Golden-ratio steps spread the phases of the bundles evenly whatever the number of relations.
pub(crate) fn signal_rhythms(edges: &[EdgeGeometry], settings: &RenderSettings) -> Vec<SignalRhythm> {
    let sharing = |index: usize, leaving: bool| -> Vec<usize> { (0..edges.len()).filter(|&other| at_one_point(edges, index, other, leaving)).collect() };
    (0..edges.len())
        .map(|index| {
            let leaving = sharing(index, true);
            let entering = sharing(index, false);
            let converges = entering.len() > leaving.len();
            let bundle = if converges { entering } else { leaving };
            let longest = bundle.iter().map(|&other| signal_length(&edges[other].points)).fold(0.0, f64::max);
            let thinning = 1.0 + (bundle.len() - 1) as f64 * settings.signal_fan_thinning;
            let spacing = settings.signal_spacing_pixels.min(longest + settings.signal_pause_pixels) * thinning;
            let place = bundle.iter().position(|&other| other == index).unwrap_or(0);
            // A bundle that converges meets at the end of its lines: the phase counts from there.
            let reach = if converges { signal_length(&edges[index].points) / spacing } else { 0.0 };
            let phase = (bundle[0] as f64 * 0.618_034 + place as f64 / bundle.len() as f64 + reach).fract();
            SignalRhythm { spacing, phase }
        })
        .collect()
}

/// The line as a dot rides it: the length of the rounded path and, for every bend, the distance from the start to
/// its middle. A rounded corner is shorter than the corner of the polyline.
fn signal_track(points: &[[f64; 2]]) -> (f64, Vec<f64>) {
    let drawn = drawn_line(points, CORNER_RADIUS, [0.0; 2], &Crossed::default());
    let points = &drawn.points;
    let piece = |index: usize| (points[index][0] - points[index - 1][0]).hypot(points[index][1] - points[index - 1][1]);
    let mut corners = drawn.corners.iter().peekable();
    let (mut length, mut cut, mut bends) = (0.0, 0.0, Vec::new());
    for index in 1..points.len() {
        let last = index + 1 == points.len();
        let extent = match corners.peek() {
            Some(corner) if !last && corner.at == points[index] => corners.next().map_or(0.0, |corner| corner.reach),
            _ => 0.0,
        };
        length += piece(index) - cut - extent;
        if !last {
            let curve = extent * SMOOTH_CORNER_LENGTH;
            bends.push(length + curve / 2.0);
            length += curve;
        }
        cut = extent;
    }
    (length, bends)
}

/// Place of a word relative to its dot.
enum WordPlace {
    /// A line without a bend: one place.
    Still([f64; 2]),
    /// A line with bends: the `values` and `keyTimes` of a shift of the word within the period of its group.
    Moving(String, String),
}

/// The line of a relation for its signals. `hook` — the line leaves a trunk and comes back to it, with its label
/// to the right of it; `band` — the band the line is drawn as.
#[derive(Clone, Copy)]
struct SignalLine<'a> {
    points: &'a [[f64; 2]],
    hook: bool,
    band: Option<&'a BandShape>,
}

/// Where the word of a dot stands on each piece of the line and when it moves from one place to the next.
/// `ride` — the share of the period the dot is on the line; a dot of a reply rides the line backwards.
/// On a hook the word keeps off the label beside it, whichever way the dot rides: above the upper arm, inside
/// the hook on its upright piece, under the lower arm.
/// `round` — the round of a sequence: one dot is on its way at a time, so the word of a reply rides under the
/// line as the word of a signal does, and the label above the line stays at its arrow.
fn signal_word_places(line: SignalLine, word: &str, back: bool, ride: f64, round: bool) -> WordPlace {
    let points = line.points;
    let aside = SIGNAL_WORD_ASIDE + text::text_width(word, SIGNAL_WORD_FONT) / 2.0;
    let place = |index: usize| match (points[index][1] == points[index + 1][1], back) {
        _ if line.band.is_some() => band_word_place(line.band.expect("a band"), points, index, aside, back),
        (true, _) if line.hook => [0.0, if index == 0 { SIGNAL_WORD_ABOVE } else { SIGNAL_WORD_BELOW }],
        (false, _) if line.hook => [-aside, SIGNAL_WORD_LEVEL],
        (true, false) => [0.0, SIGNAL_WORD_BELOW],
        (true, true) if round => [0.0, SIGNAL_WORD_BELOW],
        (true, true) => [0.0, SIGNAL_WORD_ABOVE],
        (false, false) => [aside, SIGNAL_WORD_LEVEL],
        (false, true) => [-aside, SIGNAL_WORD_LEVEL],
    };
    let (length, bends) = signal_track(points);
    if bends.is_empty() {
        return WordPlace::Still(place(0));
    }
    // Each bend: the place before it until the window opens, the place after it from the moment the window closes.
    // A window reaches no further than half the way to the neighbouring bend or to the end of the line.
    let mut keys: Vec<(f64, [f64; 2])> = Vec::new();
    for (index, &middle) in bends.iter().enumerate() {
        let before = if index == 0 { 0.0 } else { bends[index - 1] };
        let after = bends.get(index + 1).copied().unwrap_or(length);
        keys.push((middle - SIGNAL_WORD_TURN.min((middle - before) / 2.0), place(index)));
        keys.push((middle + SIGNAL_WORD_TURN.min((after - middle) / 2.0), place(index + 1)));
    }
    if back {
        keys.reverse();
    }
    let moment = |distance: f64| ride * if back { 1.0 - distance / length } else { distance / length };
    let first = keys[0].1;
    let last = keys[keys.len() - 1].1;
    let pair = |place: [f64; 2]| format!("{},{}", number(place[0]), number(place[1]));
    let values = std::iter::once(first).chain(keys.iter().map(|key| key.1)).chain([last]).map(pair);
    let times = std::iter::once(0.0).chain(keys.iter().map(|key| moment(key.0))).chain([1.0]).map(share);
    WordPlace::Moving(values.collect::<Vec<_>>().join(";"), times.collect::<Vec<_>>().join(";"))
}

/// Dots of one direction. One unit of the path is the distance between two dots — `spacing` — and `period` is the
/// time a dot needs to cross it, so the dots of every relation have one speed.
///   * Without a word: the whole path twice, a dash of no length with a round cap and the glow under it, moved by
///     the style animation with the period of the relation.
///   * With a word: the dot and its word are two groups that ride the path on one clock, so the word cannot drift
///     from its dot; the word is returned apart, for the layer above the labels.
///     As many groups as dots fit on the path, and no fewer than there are variants of the word; each rides once
///     and waits unseen for the rest of its period, so a dot leaves every spacing and each carries its own word.
///   * `round` — the dots of a round of a sequence: always groups, with or without a word, one for each variant
///     of the word and one at least. A negative `phase` — the groups do not run yet when the picture opens: the
///     first one starts that share of the period later, the next ones a period apart.
#[allow(clippy::too_many_arguments)]
fn signal_dots(
    path: &str,
    points: SignalLine,
    length: f64,
    tone: &str,
    words: &[String],
    back: bool,
    phase: f64,
    spacing: f64,
    period: f64,
    round: bool,
) -> [String; 2] {
    let units = length / spacing;
    let worded = words.iter().any(|word| !word.is_empty());
    let silent = [String::new()];
    let words = if round && !worded { &silent[..] } else { words };
    if !worded && !round {
        let attributes = format!(
            r#"d="{path}" pathLength="{}" style="animation-delay: -{}s""#,
            number(units),
            number(phase * period)
        );
        let class = if back { "signal signal-back" } else { "signal" };
        return [
            format!(
                r#"<g class="{tone}" style="--signal-period: {}s"><path class="{class} signal-glow" {attributes}/><path class="{class}" {attributes}/></g>"#,
                number(period)
            ),
            String::new(),
        ];
    }
    let count = if round { words.len() as f64 } else { units.ceil().max(words.len() as f64) };
    // Shares of the group's period: the ride, and the fade of the word at each end of it.
    let ride = units / count;
    let fade = ride * (SIGNAL_WORD_FADE / length).min(0.5);
    let key_points = if back { "1;0;0" } else { "0;1;1" };
    deal_words(words, count as usize, path, back)
        .into_iter()
        .enumerate()
        .map(|(index, word)| {
            // The place beside the dot depends on the width of the word.
            let places = signal_word_places(points, word, back, ride, round);
            let begin = match phase < 0.0 {
                true => number((index as f64 - phase) * period),
                false => format!("-{}", number((phase + index as f64) * period)),
            };
            let timing = format!(r#"dur="{}s" begin="{begin}s" repeatCount="indefinite""#, number(count * period));
            let silent = round && word.is_empty();
            let word = match &places {
                WordPlace::Still([x, y]) => format!(r#"<text x="{}" y="{}">{}</text>"#, number(*x), number(*y), escape(word)),
                WordPlace::Moving(values, times) => format!(
                    r#"<text>{}<animateTransform attributeName="transform" type="translate" {timing} values="{values}" keyTimes="{times}"/></text>"#,
                    escape(word)
                ),
            };
            // The same ride for the dot and for its word: one clock, two layers.
            let riding = format!(
                r#"<animateMotion {timing} calcMode="linear" keyPoints="{key_points}" keyTimes="0;{ride};1" path="{path}"/><animate attributeName="opacity" {timing} values="0;1;1;0;0" keyTimes="0;{};{};{ride};1"/>"#,
                share(fade),
                share(ride - fade),
                ride = share(ride)
            );
            [
                // The one dot of a round is larger than a dot of a stream: the eye follows it alone.
                match round {
                    true => format!(r#"<g class="signal-word {tone}" opacity="0"><circle r="6.5" class="signal-glow"/><circle r="2.2"/>{riding}</g>"#),
                    false => format!(r#"<g class="signal-word {tone}" opacity="0"><circle r="4.5" class="signal-glow"/><circle r="1.5"/>{riding}</g>"#),
                },
                if silent { String::new() } else { format!(r#"<g class="signal-word {tone}" opacity="0">{word}{riding}</g>"#) },
            ]
        })
        .fold([String::new(), String::new()], |[dots, words], [dot, word]| [dots + &dot, words + &word])
}

/// The words of the groups of one direction, in the order of the groups: shuffled rounds of the variants, so the
/// boxes seem to send them at random, and the same layout always gives the same picture — the seed is the line
/// itself. A round does not start with the word the round before ended with.
fn deal_words<'a>(words: &'a [String], count: usize, path: &str, back: bool) -> Vec<&'a str> {
    let variants: Vec<&str> = words.iter().map(String::as_str).collect();
    let seed = path
        .bytes()
        .fold(2_166_136_261 ^ back as u32, |hash, byte| (hash ^ byte as u32).wrapping_mul(16_777_619));
    let mut random = Random::new(seed);
    let mut dealt: Vec<&str> = Vec::with_capacity(count + variants.len());
    while dealt.len() < count {
        let mut round = random.shuffled(&variants);
        if round.len() > 1 && dealt.last() == round.first() {
            round.swap(0, 1);
        }
        dealt.extend(round);
    }
    dealt.truncate(count);
    // The groups go round: the last one is followed by the first.
    if count > 2 && dealt[count - 1] == dealt[0] {
        let fits = |word: &&str| *word != dealt[0] && *word != dealt[count - 2];
        if let Some(other) = variants.iter().copied().find(fits) {
            dealt[count - 1] = other;
        }
    }
    dealt
}

/// The word of a dot stands right beside it, never on a diagonal: under the dot, centred, where the line runs across,
/// and to the right of the dot, level with it, where the line runs down. The word of a reply mirrors that — above
/// the dot and to the left of it — so two words that pass each other on one line do not meet. Pixels from the dot
/// centre: to the near end of the word, to its baseline above and below the dot, and to the baseline that puts the
/// middle of the letters level with the dot.
/// Font of the word as the styles set it: the width of the word comes from it.
const SIGNAL_WORD_FONT: f64 = 7.0;
const SIGNAL_WORD_ASIDE: f64 = 7.0;
const SIGNAL_WORD_ABOVE: f64 = -7.0;
const SIGNAL_WORD_BELOW: f64 = 11.5;
const SIGNAL_WORD_LEVEL: f64 = 2.2;
/// At a bend the word moves from one place to the other while the dot goes this far to the middle of the bend and
/// as far after it.
const SIGNAL_WORD_TURN: f64 = 10.0;
/// Length of the curve of a rounded right corner, in its extents along one side.
const SMOOTH_CORNER_LENGTH: f64 = 1.69;
/// Stretch of the path over which a dot with a word appears and disappears, in pixels.
const SIGNAL_WORD_FADE: f64 = 16.0;

/// Half a gap where a line passes under another one, in pixels.
pub(crate) const CROSSING_GAP: f64 = 4.0;

/// A crossing the picture cuts a gap at: the relation cut, the one that passes over it, and the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Crossing {
    pub cut: usize,
    pub over: usize,
    pub point: [f64; 2],
}

/// The crossings of the relations the picture cuts: two lines cross at right angles inside straight pieces of both,
/// away from their bends. The secondary line of a main/secondary pair gets the gap; of two equal lines — the
/// horizontal one.
pub(crate) fn crossings(edges: &[EdgeGeometry]) -> Vec<Crossing> {
    let margin = CROSSING_GAP + 1.0;
    let pieces = |edge: &EdgeGeometry| -> Vec<([f64; 2], [f64; 2])> {
        edge.points.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let inside = |value: f64, a: f64, b: f64| value > a.min(b) + margin && value < a.max(b) - margin;
    let mut found = Vec::new();
    for first in 0..edges.len() {
        for second in first + 1..edges.len() {
            for (a0, a1) in pieces(&edges[first]) {
                for (b0, b1) in pieces(&edges[second]) {
                    let a_horizontal = a0[1] == a1[1];
                    let b_horizontal = b0[1] == b1[1];
                    if a_horizontal == b_horizontal {
                        continue;
                    }
                    let (horizontal, vertical) = if a_horizontal { ((a0, a1), (b0, b1)) } else { ((b0, b1), (a0, a1)) };
                    let point = [vertical.0[0], horizontal.0[1]];
                    if !inside(point[0], horizontal.0[0], horizontal.1[0])
                        || !inside(point[1], vertical.0[1], vertical.1[1])
                    {
                        continue;
                    }
                    let (cut, over) = match (edges[first].primary, edges[second].primary) {
                        (true, false) => (second, first),
                        (false, true) => (first, second),
                        _ if a_horizontal => (first, second),
                        _ => (second, first),
                    };
                    found.push(Crossing { cut, over, point });
                }
            }
        }
    }
    found
}

/// The points where each relation crosses another line, over or under it (`crossings`); a band crosses nothing.
pub(crate) fn crossed_points(edges: &[EdgeGeometry], bands: &[Option<&BandShape>]) -> Vec<Vec<[f64; 2]>> {
    let lines: Vec<usize> = (0..edges.len()).filter(|&index| bands.get(index).copied().flatten().is_none()).collect();
    let alone: Vec<EdgeGeometry> = lines.iter().map(|&index| edges[index].clone()).collect();
    let mut points = vec![Vec::new(); edges.len()];
    for crossing in crossings(&alone) {
        for index in [crossing.cut, crossing.over] {
            points[lines[index]].push(crossing.point);
        }
    }
    points
}

/// How far a point of a line lies from each of its ends along its route: [from the start, to the end]; None off
/// the route.
fn along_route(points: &[[f64; 2]], point: [f64; 2]) -> Option<[f64; 2]> {
    let length = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    let total: f64 = points.windows(2).map(|pair| length(pair[0], pair[1])).sum();
    let mut before = 0.0;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let on = (a[0] == b[0] && point[0] == a[0] || a[1] == b[1] && point[1] == a[1])
            && point[0] >= a[0].min(b[0]) && point[0] <= a[0].max(b[0]) && point[1] >= a[1].min(b[1]) && point[1] <= a[1].max(b[1]);
        if on {
            let start = before + length(a, point);
            return Some([start, total - start]);
        }
        before += length(a, b);
    }
    None
}

/// Whether the gap of a crossing at `point` would leave its line less than `stem` of its own line before an end —
/// before its head, `backs` under it, or before its end where it has none: the head would stand alone.
fn cuts_an_end(points: &[[f64; 2]], backs: [f64; 2], point: [f64; 2], stem: f64) -> bool {
    stem > 0.0 && along_route(points, point).is_some_and(|away| (0..2).any(|end| away[end] - CROSSING_GAP - backs[end] < stem))
}

/// Crossing points where each relation is cut (`crossings`). A gap that would cut a line's end off from its line —
/// less than `stem` of it left before its head, or before an end with none — goes into the other line of the
/// crossing when that line keeps the room; where neither does the gap stays where `crossings` puts it, and the
/// crossing is the routing's. `backs` — how far each end of each line stops under its head.
pub(crate) fn crossing_gaps(edges: &[EdgeGeometry], backs: &[[f64; 2]], stem: f64) -> Vec<Vec<[f64; 2]>> {
    let mut gaps = vec![Vec::new(); edges.len()];
    for crossing in crossings(edges) {
        let short = |index: usize| cuts_an_end(&edges[index].points, backs.get(index).copied().unwrap_or_default(), crossing.point, stem);
        let cut = if short(crossing.cut) && !short(crossing.over) { crossing.over } else { crossing.cut };
        gaps[cut].push(crossing.point);
    }
    gaps
}

/// The profile of the fade of a line under its crossings (`render.crossing_fade` and the keys after it): a disc
/// `radius` pixels in radius about the crossing point, the line at its floor, opacity `least`, within `clear` of the
/// point, rising from there to whole at the rim along an exponential of length `fall` — whole most of the way, falling
/// sharply to its floor just before the line over it —, drawn as `steps` stops.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CrossingFade {
    pub radius: f64,
    pub least: f64,
    pub clear: f64,
    pub fall: f64,
    pub steps: usize,
}

impl CrossingFade {
    /// The stops of the fade's radial gradient, from the centre to the rim, as (offset, opacity of the mask's ink):
    /// the ink `1 - least` within `clear`, then `steps` stops on the opacity of the line, rising from `least` along
    /// `1 - exp(-(r - clear) / fall)` scaled to be whole at the rim. The ink left at a stop is its deepest times the
    /// square of the share of steps left: stops dense where the exponential bends most, so straight pieces between
    /// them follow it within a few hundredths.
    fn stops(self) -> Vec<(f64, f64)> {
        let clear = self.clear.clamp(0.0, self.radius);
        let reach = 1.0 - (-(self.radius - clear) / self.fall).exp();
        let steps = self.steps.max(1);
        let deepest = 1.0 - self.least.clamp(0.0, 1.0);
        let mut stops = vec![(0.0, deepest)];
        for step in 0..=steps {
            let share = (1.0 - step as f64 / steps as f64).powi(2);
            let distance = clear - self.fall * (1.0 - (1.0 - share) * reach).ln();
            stops.push(((distance / self.radius).min(1.0), deepest * share));
        }
        stops
    }
}

/// The definitions that fade the lines under their crossings, `gaps` as `crossing_gaps` gives them: one radial
/// gradient (`CrossingFade`) and one white page `size` big for the picture, and a mask for each line with a crossing
/// gap, its id `gap-<index>` — the page, and a disc of the fade's radius at each crossing point. The mask lowers the
/// opacity of the line itself, so the line fades to whatever lies under it, in either theme. The mask and its page
/// stand in the picture's own coordinates, so a view of a part of the picture keeps them. Discs that overlap
/// multiply; lines crossing at one point give one disc. Empty without a gap.
pub(crate) fn crossing_fades(gaps: &[Vec<[f64; 2]>], size: [&str; 2], fade: CrossingFade) -> String {
    let [width, height] = size;
    let mut defs = String::new();
    for (index, points) in gaps.iter().enumerate().filter(|(_, points)| !points.is_empty()) {
        if defs.is_empty() {
            let stops: String = fade
                .stops()
                .into_iter()
                .map(|(offset, ink)| format!(r#"<stop offset="{}" stop-opacity="{}"/>"#, number(offset), number(ink)))
                .collect();
            let _ = write!(
                defs,
                r##"
    <radialGradient id="gap-fade">{stops}</radialGradient>
    <rect id="gap-page" width="{width}" height="{height}" fill="#fff"/>"##
            );
        }
        let _ = write!(defs, r##"
    <mask id="gap-{index}" maskUnits="userSpaceOnUse" x="0" y="0" width="{width}" height="{height}"><use href="#gap-page"/>"##);
        let mut seen: Vec<[f64; 2]> = Vec::new();
        for &point in points {
            if seen.iter().any(|other| (other[0] - point[0]).hypot(other[1] - point[1]) < SAME_POINT) {
                continue;
            }
            seen.push(point);
            let _ = write!(defs, r#"<circle cx="{}" cy="{}" r="{}" fill="url(#gap-fade)"/>"#, number(point[0]), number(point[1]), number(fade.radius));
        }
        defs.push_str("</mask>");
    }
    defs
}

/// How far each end of a line stops under its head, as `render_edge` draws it outside a sequence: a typed line by its
/// look, a plain one under its arrowhead at the target.
pub(crate) fn end_backs(edge: &EdgeGeometry, typed: Option<&LineLook>) -> [f64; 2] {
    match typed {
        Some(look) => cut_under_heads(&mut edge.points.clone(), look, ARROW_TIP_GAP),
        None if edge.points.len() >= 2 => [0.0, plain_back(&edge.points)],
        None => [0.0; 2],
    }
}

/// A step number on its plate: the plate from `left`, the digits on the text line `baseline`. The number in reverse:
/// a plate of the muted text colour, digits of the canvas colour. The digits have no descender, so the plate is
/// centred on the middle of their height, not on the text line.
fn step_plate(step: &str, left: f64, baseline: f64) -> String {
    plate_at(step, left, baseline - text::STEP_BADGE_RAISE_EM * text::STEP_BADGE_FONT, "step-plate")
}

/// `layers` — the layers of the plate of a label of a sequence, inside blocks of steps; none in a picture of
/// another kind.
pub(crate) fn render_edge_label(edge: &EdgeGeometry, background: bool, layers: Option<String>) -> Option<String> {
    let label = edge.label.as_ref()?;
    let (_, _, text_class) = arrow_classes(&edge.variant);
    let text_box = &label.text_box;
    let center_x = number(text_box.x + text_box.width / 2.0);
    let lines: Vec<&str> = label.text.lines().collect();
    // The first line of a label with a step badge is drawn in two parts: the digits on their plate and the rest
    // after it, centred together. The dot of the number is not drawn.
    let badge = label
        .step_badge
        .then(|| lines.first().and_then(|line| text::split_step(line)))
        .flatten();
    let top = text_box.y;
    let baseline = |index: usize| top + text::EDGE_LABEL_BASELINE + index as f64 * text::EDGE_LABEL_LINE_STEP;
    let mut parts = vec![render_plate(text_box, background, layers.is_some()), layers.unwrap_or_default()];
    for (index, line) in lines.iter().enumerate() {
        if let (0, Some((step, rest))) = (index, badge) {
            let plate = text::step_plate_width(step);
            let left = text_box.x + (text_box.width - text::step_line_width(step, rest, text_box.size)) / 2.0;
            parts.push(step_plate(step, left, baseline(0)));
            if !rest.is_empty() {
                parts.push(format!(
                    r#"<text x="{}" y="{}" class="{text_class}" font-size="{}">{}</text>"#,
                    number(left + plate + text::STEP_BADGE_TEXT_GAP),
                    number(baseline(0)),
                    number(text_box.size),
                    escape(rest)
                ));
            }
            continue;
        }
        parts.push(format!(
            r#"<text x="{center_x}" y="{}" class="{text_class}" font-size="{}" text-anchor="middle">{}</text>"#,
            number(baseline(index)),
            number(text_box.size),
            escape(line)
        ));
    }
    // Technology goes on the bottom line, as in a node, in its own colour.
    if let Some(technology) = &label.technology {
        parts.push(format!(
            r#"<text x="{center_x}" y="{}" class="t-edge-technology" font-size="{}" text-anchor="middle">{}</text>"#,
            number(
                top + lines.len() as f64 * text::EDGE_LABEL_LINE_STEP + text::EDGE_TECHNOLOGY_LINE_STEP
            ),
            number(text::EDGE_TECHNOLOGY_FONT),
            escape(technology)
        ));
    }
    // The label of a relation with a hint is underlined, line by line, by a dotted line: the sign of a hint. A step
    // number on its plate and the gap after it are not underlined: the line starts at the first letter after them.
    if edge.hint.is_some() {
        let drop = text::HINT_UNDERLINE_DROP_EM * text_box.size;
        let under: Vec<String> = lines
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                let (left, width) = match (index, badge) {
                    (0, Some((_, ""))) => return None,
                    (0, Some((step, rest))) => {
                        let left = text_box.x + (text_box.width - text::step_line_width(step, rest, text_box.size)) / 2.0;
                        (left + text::step_plate_width(step) + text::STEP_BADGE_TEXT_GAP, text::text_width(rest, text_box.size))
                    }
                    _ => {
                        let width = text::text_width(line, text_box.size);
                        (text_box.x + (text_box.width - width) / 2.0, width)
                    }
                };
                Some(format!("M {} {} h {}", number(left), number(baseline(index) + drop), number(width)))
            })
            .collect();
        if !under.is_empty() {
            parts.push(format!(r#"<path d="{}" class="genetic-hint-underline"/>"#, under.join(" ")));
        }
    }
    let classes = type_list(&edge.lineage);
    let classes = if classes.is_empty() { classes } else { format!(r#" class="{}""#, classes.trim_start()) };
    // A label that stands for other relations too names them: the hover lights them with its own, as a trunk does.
    let stands_for = if label.stands_for.is_empty() {
        String::new()
    } else {
        format!(r#" data-label-for="{}""#, escape(&label.stands_for.join(" ")))
    };
    let group = format!("<g{classes} {}{stands_for}>{}</g>", edge_attributes(edge), parts.join(""));
    Some(wrap_in_link(edge.href.as_deref(), group))
}

/// Relation hover rail: a wide invisible line over the relation; for a relation with a link, a link. The rail of a
/// band is as wide as the band with its outline. The rail carries the hint of its relation, the text of the spec in
/// `data-hint`, for the hint script.
pub(crate) fn render_hover_rail(edge: &EdgeGeometry, band: Option<&BandShape>) -> String {
    let width = band.map(|band| format!(r#" style="stroke-width:{}""#, number(band.outer_width()))).unwrap_or_default();
    let hint = hint_attribute(edge.hint.as_deref());
    let rail = format!(
        r#"<path class="relationship-hit-rail" data-hit-edge="{}"{}{width}{hint} d="{}"/>"#,
        escape(&edge.id),
        has_link(edge.href.as_deref()),
        edge_path(edge)
    );
    wrap_in_link(edge.href.as_deref(), rail)
}

/// The hint of an element as its attribute `data-hint`, the HTML the hint script shows — `hints::html` —, with its
/// line breaks; nothing for an element without a hint.
pub(crate) fn hint_attribute(hint: Option<&str>) -> String {
    hint.map(|hint| format!(r#" data-hint="{}""#, attribute_text(&crate::hints::html(hint)))).unwrap_or_default()
}

/// Text for an attribute value: escaped, with its line breaks and tabs as character references, which an attribute
/// keeps; written as they are, a parser turns them into spaces.
fn attribute_text(text: &str) -> String {
    escape(text).replace('\n', "&#10;").replace('\t', "&#9;").replace('\r', "&#13;")
}

pub(crate) fn arrow_markers() -> String {
    ["default", "emphasis", "security"]
        .iter()
        .map(|variant| {
            let id = if *variant == "default" { "arrowhead".to_string() } else { format!("arrowhead-{variant}") };
            format!(r#"<marker id="{id}" markerWidth="5" markerHeight="7" refX="1" refY="3.5" orient="auto"><polygon points="0 0, 5 3.5, 0 7" class="m-{variant}"/></marker>"#)
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A polyline drawn with corners of CORNER_RADIUS and no crossing.
    fn rounded_path(points: &[[f64; 2]]) -> String {
        stroke_path(&[drawn_line(points, CORNER_RADIUS, [0.0; 2], &Crossed::default()).strokes.iter().map(|(stroke, _)| *stroke).collect()])
    }
    use crate::drawing::styles::node_type_css;

    /// An end on the bottom of a node with a volume lies on the bottom of the volume, an end on the right of a
    /// stack on its right side; an end on another side, or on a flat node, stays.
    #[test]
    fn the_ends_of_a_line_land_on_the_volume() {
        let tile = ([100.0, 100.0, 300.0, 172.0], [0.0, 7.0]);
        let stack = ([400.0, 100.0, 600.0, 172.0], [6.0, 6.0]);
        let volumes = [tile, stack];
        // Into the bottom of the tile from below, and out of it downwards.
        assert_eq!(landed(&[[200.0, 300.0], [200.0, 172.0]], &volumes), [[200.0, 300.0], [200.0, 179.0]]);
        assert_eq!(landed(&[[200.0, 172.0], [200.0, 300.0], [350.0, 300.0]], &volumes), [[200.0, 179.0], [200.0, 300.0], [350.0, 300.0]]);
        // The right side of a tile, its top, a flat node: as they were.
        for points in [[[350.0, 136.0], [300.0, 136.0]], [[200.0, 20.0], [200.0, 100.0]], [[200.0, 400.0], [200.0, 372.0]]] {
            assert_eq!(landed(&points, &volumes), points);
        }
        // A stack: by its full reach into the bottom and into the right side.
        assert_eq!(landed(&[[500.0, 300.0], [500.0, 172.0]], &volumes), [[500.0, 300.0], [500.0, 178.0]]);
        assert_eq!(landed(&[[700.0, 136.0], [600.0, 136.0]], &volumes), [[700.0, 136.0], [606.0, 136.0]]);
        // A piece shorter than the reach keeps its end.
        assert_eq!(landed(&[[200.0, 177.0], [200.0, 172.0]], &volumes), [[200.0, 177.0], [200.0, 172.0]]);
    }

    /// A line of a type with a relation look: its class, width and heads at both ends, its point on the border; its
    /// colour in both themes; a line without a look as before.
    #[test]
    fn a_typed_line_takes_its_look_and_heads() {
        let mut types = crate::project::tests::home().node_types(None).unwrap();
        types.get_mut("database").unwrap().look = crate::settings::RelationLook {
            color: Some("#7c3aed".into()),
            color_dark: Some("#a78bfa".into()),
            width: Some(2.0),
            start: Some("er-one".into()),
            end: Some("er-zero-many".into()),
            ..Default::default()
        };
        let mut edge = line("store", "solid", serde_json::json!([[0, 0], [0, 100]]));
        let untyped = render_edge(&edge, &[], None, false, None, &Merged::default());
        edge.kind = Some("database".into());
        let look = line_look(&edge, &types).unwrap();
        let drawn = render_edge(&edge, &[], None, false, Some(&look), &Merged::default());
        assert!(drawn.contains(r#"data-edge-kind="database""#), "{drawn}");
        assert!(drawn.contains(r#"class="l-database" stroke-width="2""#), "{drawn}");
        assert!(drawn.contains(r##"marker-start="url(#head-er-one-database)" marker-end="url(#head-er-zero-many-database)""##), "{drawn}");
        // The crow's foot draws its own line from its circle on: the line stops at the back of the head.
        assert_eq!(numbers_of(&drawn).last(), Some(&[0.0, 100.0 - ARROW_TIP_GAP - 8.2 * 2.0]));
        assert!(untyped.contains(r#"class="a-default" stroke-width="1.5""#) && !untyped.contains("data-edge-kind"));
        let css = node_type_css(&types, &["database"].into_iter().collect(), &Default::default());
        assert!(css.contains("--database-line: #7c3aed;") && css.contains("--database-line: #a78bfa;"), "{css}");
        assert!(css.contains(".hs-database { fill: none; stroke: var(--database-line); }"));
        // The hover keeps the width of a line: no rule of the types widens it.
        assert!(!css.contains("data-relationship-preview"), "{css}");
        assert!(!node_type_css(&types, &Default::default(), &Default::default()).contains("-line"));
        let markers = typed_markers([&look].into_iter());
        assert_eq!(markers.matches("<marker").count(), 2);
    }

    /// The points of the `d` of a drawn path.
    fn numbers_of(drawn: &str) -> Vec<[f64; 2]> {
        let d = drawn.split(r#" d=""#).nth(1).unwrap();
        let numbers: Vec<f64> = d[..d.find('"').unwrap()].split(' ').filter_map(|part| part.parse().ok()).collect();
        numbers.chunks(2).map(|pair| [pair[0], pair[1]]).collect()
    }

    /// A relation line of the given style through the points.
    fn line(id: &str, line: &str, points: serde_json::Value) -> EdgeGeometry {
        serde_json::from_value(serde_json::json!({
            "id": id, "from": id, "to": "hub", "variant": "default", "line": line, "points": points
        }))
        .unwrap()
    }

    /// A label that stands for other relations names them in `data-label-for`, which the hover lights with its own; a
    /// label of its relation alone carries no such attribute.
    #[test]
    fn a_label_names_the_relations_it_stands_for() {
        let labelled = |stands_for: &[&str]| -> EdgeGeometry {
            serde_json::from_value(serde_json::json!({
                "id": "m3", "from": "meta", "to": "rest", "variant": "default", "points": [[0, 0], [100, 0]],
                "label": { "text": "pipelines", "stands_for": stands_for, "x": 30, "y": 4, "width": 40, "height": 12, "size": 9 }
            }))
            .unwrap()
        };
        let fan = render_edge_label(&labelled(&["m4", "m5"]), false, None).unwrap();
        assert!(fan.contains(r#"data-edge-id="m3" data-edge-label="pipelines" data-label-for="m4 m5">"#), "{fan}");
        let own = render_edge_label(&labelled(&[]), false, None).unwrap();
        assert!(!own.contains("data-label-for"), "{own}");
    }

    /// A gap never cuts a head off from its line: the horizontal line, which takes the gap
    /// of two equal lines, ends with its arrowhead 12 pixels past the crossing — the gap would leave it a stem shorter
    /// than `render.crossing_stem` before the head —, so the vertical line takes the gap. With the stem 0 the gap stays
    /// where it was; where the vertical line has an end as near, it stays too.
    #[test]
    fn a_crossing_gap_never_cuts_a_head_off_its_line() {
        const STEM: f64 = 6.0;
        let near_head = line("s11", "solid", serde_json::json!([[0, 96], [132, 96]]));
        let far_ends = line("m9", "solid", serde_json::json!([[120, 200], [120, 0]]));
        let edges = [near_head, far_ends];
        let backs: Vec<[f64; 2]> = edges.iter().map(|edge| end_backs(edge, None)).collect();
        assert_eq!(crossings(&edges)[0].cut, 0, "of two equal lines the horizontal one is cut");
        assert_eq!(crossing_gaps(&edges, &backs, STEM), [vec![], vec![[120.0, 96.0]]], "the gap goes into the vertical line");
        assert_eq!(crossing_gaps(&edges, &backs, 0.0), [vec![[120.0, 96.0]], vec![]], "with the stem 0 it stays");
        let near_end = line("m9", "solid", serde_json::json!([[120, 200], [120, 90]]));
        let both = [edges[0].clone(), near_end];
        let backs: Vec<[f64; 2]> = both.iter().map(|edge| end_backs(edge, None)).collect();
        assert_eq!(crossing_gaps(&both, &backs, STEM), [vec![[120.0, 96.0]], vec![]], "both ends near: the gap stays");
    }

    /// A crossing one rail from a corner stands inside the reach of its curve: the curve ends the room before it, so
    /// the crossing lies on a straight piece; a crossing farther off leaves the
    /// line's one radius, and so does a crossing on another piece.
    #[test]
    fn a_corner_ends_its_curve_before_a_crossing() {
        const RAIL: f64 = 12.0;
        const ROOM: f64 = 6.0;
        let points = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [200.0, 100.0]];
        let reaches = |crossings: Vec<[f64; 2]>| -> Vec<f64> {
            drawn_line(&points, CORNER_RADIUS, [0.0; 2], &Crossed { points: crossings, room: ROOM }).corners.iter().map(|corner| corner.reach).collect()
        };
        let full = CORNER_RADIUS * SMOOTH_EXTENT;
        assert!(full > RAIL, "the radius reaches past a rail: {full}");
        assert_eq!(reaches(vec![]), [full, full]);
        assert_eq!(reaches(vec![[100.0 - RAIL, 0.0]]), [RAIL - ROOM, full], "on the leg before the first corner");
        assert_eq!(reaches(vec![[100.0, RAIL]]), [RAIL - ROOM, full], "on the leg after it");
        assert_eq!(reaches(vec![[100.0, 50.0]]), [full, full], "far from both corners");
        assert_eq!(reaches(vec![[100.0 - 3.0, 0.0]]), [LEAST_REACH, full], "never below the least reach");
    }

    /// The fade under a crossing of the model: the line at its floor within the clear radius, whole at the rim, its opacity
    /// rising along the exponential — the straight pieces between the stops within a few hundredths of it —; the disc
    /// never reaches past the gap and the stem a crossing keeps before a head (`crossing_gaps`).
    #[test]
    fn a_crossing_fades_to_its_floor_along_an_exponential() {
        const CLOSE: f64 = 0.04;
        const SAMPLES: usize = 200;
        let render = crate::settings::Settings::for_tests().render;
        let fade = CrossingFade {
            radius: render.crossing_fade,
            least: render.crossing_fade_least,
            clear: render.crossing_fade_clear,
            fall: render.crossing_fade_fall, steps: render.crossing_fade_steps };
        assert!(fade.radius <= CROSSING_GAP + render.crossing_stem, "the fade reaches a head's stem");
        let stops = fade.stops();
        let deepest = 1.0 - fade.least;
        assert_eq!(stops[..2], [(0.0, deepest), (fade.clear / fade.radius, deepest)], "at its floor within the clear radius");
        assert_eq!(*stops.last().unwrap(), (1.0, 0.0), "whole at the rim");
        assert!(stops.windows(2).all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 >= pair[1].1), "{stops:?}");
        let reach = 1.0 - (-(fade.radius - fade.clear) / fade.fall).exp();
        for sample in 0..=SAMPLES {
            let offset = fade.clear / fade.radius + (1.0 - fade.clear / fade.radius) * sample as f64 / SAMPLES as f64;
            let exact = fade.least + (1.0 - fade.least) * (1.0 - (-(offset * fade.radius - fade.clear) / fade.fall).exp()) / reach;
            let pair = stops.windows(2).find(|pair| pair[0].0 <= offset && offset <= pair[1].0).unwrap();
            let ink = pair[0].1 + (pair[1].1 - pair[0].1) * (offset - pair[0].0) / (pair[1].0 - pair[0].0);
            assert!((1.0 - ink - exact).abs() < CLOSE, "at {offset}: {} against {exact}", 1.0 - ink);
        }
    }

    /// The stroke-dashoffset a drawn line carries, 0 without the attribute.
    fn dash_offset(drawn: &str) -> f64 {
        drawn.split(r#"stroke-dashoffset=""#).nth(1).map_or(0.0, |rest| rest[..rest.find('"').unwrap()].parse().unwrap())
    }

    /// Two dashed lines into one node from two sides share their last 60 pixels and more: counted from the target, the
    /// pattern stands at one phase at every point of the shared piece, however long the lines are before it. Lines out
    /// of one node, and solid lines, carry no offset.
    #[test]
    fn dashed_lines_into_one_node_dash_in_step_on_the_shared_piece() {
        let [long, short] = [
            line("long", "dashed", serde_json::json!([[0, 20], [120, 20], [120, 100], [200, 100]])),
            line("short", "dashed", serde_json::json!([[37, 183], [120, 183], [120, 100], [200, 100]])),
        ];
        let edges = [long, short];
        assert_eq!(shared_dashed_ends(&edges), [true, true]);
        let period = DASHED_RELATION[0] + DASHED_RELATION[1];
        for along in [0.0, 25.0, 50.0] {
            let point = [200.0 - 60.0 + along, 100.0];
            let phases: Vec<f64> = edges
                .iter()
                .map(|edge| {
                    let offset = dash_offset(&render_edge(edge, &[], None, true, None, &Merged::default()));
                    let mut drawn = edge.points[..edge.points.len() - 1].to_vec();
                    drawn.push(point);
                    (drawn_length(&drawn) + offset).rem_euclid(period)
                })
                .collect();
            assert!((phases[0] - phases[1]).abs() < 0.05 || (phases[0] - phases[1]).abs() > period - 0.05, "{phases:?}");
        }
        // A crossing gap on the long line before the shared piece: the dashes start anew after it, and the offset is
        // counted on the piece after the gap, so the shared piece keeps its phase.
        let gapped = dash_offset(&render_edge(&edges[0], &[[60.0, 20.0]], None, true, None, &Merged::default()));
        let whole = dash_offset(&render_edge(&edges[0], &[], None, true, None, &Merged::default()));
        let point = [170.0, 100.0];
        let after_gap = drawn_length(&[[60.0 + CROSSING_GAP, 20.0], [120.0, 20.0], [120.0, 100.0], point]);
        let from_start = drawn_length(&[[0.0, 20.0], [120.0, 20.0], [120.0, 100.0], point]);
        let shift = ((after_gap + gapped) - (from_start + whole)).rem_euclid(period);
        assert!(shift < 0.05 || shift > period - 0.05, "{shift}");
        // Out of one node: counted from the source, as drawn — no attribute; a solid line has no dashes.
        assert!(!render_edge(&edges[0], &[], None, false, None, &Merged::default()).contains("stroke-dashoffset"));
        let solid = [line("a", "solid", serde_json::json!([[0, 0], [50, 0]])), line("b", "solid", serde_json::json!([[50, 50], [50, 0]]))];
        assert_eq!(shared_dashed_ends(&solid), [false, false]);
        // Lines of different patterns do not count each other.
        let mixed = [line("a", "dashed", serde_json::json!([[0, 0], [50, 0]])), line("b", "dotted", serde_json::json!([[50, 50], [50, 0]]))];
        assert_eq!(shared_dashed_ends(&mixed), [false, false]);
    }

    /// Every corner of one radius: a jog shorter than two corners between opposite turns is an S of two curves of the
    /// full radius; an end piece gives its corner the whole of itself; a gap cuts a curve, never shrinks it.
    #[test]
    fn every_corner_keeps_the_radius() {
        let full = CORNER_RADIUS * SMOOTH_EXTENT;
        // A jog of 12 px between two opposite turns.
        let jog = drawn_line(&[[0.0, 0.0], [60.0, 0.0], [60.0, 12.0], [120.0, 12.0]], CORNER_RADIUS, [0.0; 2], &Crossed::default());
        let turn = (1.0 - 12.0 / (2.0 * full)).acos();
        assert_eq!(jog.corners.len(), 2);
        for corner in &jog.corners {
            assert!((corner.reach - full * (turn / 2.0).tan()).abs() < 1e-9 && corner.reach == corner.full, "{corner:?}");
        }
        let slant = (jog.points[2][0] - jog.points[1][0]).hypot(jog.points[2][1] - jog.points[1][1]);
        assert!((slant - 2.0 * jog.corners[0].reach).abs() < 1e-9, "the two curves meet: {slant}");
        // An end piece of 24 px with a head: the last corner takes its full reach, the line ends on the straight.
        let end = drawn_line(&[[0.0, 0.0], [100.0, 0.0], [100.0, 24.0]], CORNER_RADIUS, [0.0, plain_back(&[[100.0, 0.0], [100.0, 24.0]])], &Crossed::default());
        assert_eq!(end.corners[0].reach, full);
        // A gap 6 px past a corner cuts into its curve and leaves the curve's radius.
        let points = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
        let parts = drawn_line(&points, CORNER_RADIUS, [0.0; 2], &Crossed::default()).cut(&points, [0.0; 2], &[[100.0, 6.0]], &Merged::default());
        assert_eq!(parts.len(), 2);
        assert!(matches!(parts[0].last(), Some(Stroke::Curve(_))), "the first part ends on the curve");
        assert!((parts[1][0].start()[1] - 6.0 - CROSSING_GAP).abs() < 1e-9);
    }

    /// The length of the line drawn through the points, its corners rounded.
    fn drawn_length(points: &[[f64; 2]]) -> f64 {
        drawn_line(points, CORNER_RADIUS, [0.0; 2], &Crossed::default()).strokes.iter().map(|(stroke, _)| stroke.length()).sum()
    }

    /// The path of the line through the points, cut at the gaps.
    fn gapped(points: &[[f64; 2]], gaps: &[[f64; 2]]) -> String {
        stroke_path(&drawn_line(points, CORNER_RADIUS, [0.0; 2], &Crossed::default()).cut(points, [0.0; 2], gaps, &Merged::default()))
    }

    #[test]
    fn rounds_corners_of_polyline() {
        assert_eq!(rounded_path(&[[0.0, 0.0], [100.0, 0.0]]), "M 0 0 L 100 0");
        assert_eq!(
            gapped(&[[0.0, 0.0], [100.0, 0.0]], &[[40.0, 0.0]]),
            "M 0 0 L 36 0 M 44 0 L 100 0"
        );
        assert_eq!(
            gapped(&[[0.0, 0.0], [100.0, 0.0]], &[[40.0, 0.0], [40.0, 0.0]]),
            "M 0 0 L 36 0 M 44 0 L 100 0"
        );
        assert_eq!(
            rounded_path(&[[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]]),
            "M 0 0 L 87.2 0 C 97.44 0 100 2.56 100 12.8 L 100 50"
        );
    }

    /// A band of 14 px with the block head: from its source flush at x = 0 to the border of its target at x = 100.
    fn band_look() -> LineLook {
        let spec = crate::spec::tests::spec_from_json(
            r##"{"types":{"flow":{"legend":"Flow","band":14}},"nodes":[{"id":"a","name":"A"}]}"##,
        );
        let settings = crate::settings::Settings::for_tests();
        let types = crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        LineLook::of("flow", &types["flow"]).unwrap()
    }

    fn band_edge(id: &str, points: Vec<[f64; 2]>) -> EdgeGeometry {
        EdgeGeometry { id: id.into(), kind: Some("flow".into()), ..legend_band_edge([[0.0, 0.0], [0.0, 0.0]]) }.with_points(points)
    }

    /// A band's corner before its head ends its curve at the back of the head. On an end piece shorter than the
    /// corner and the head it turns tighter, and the check judges it by the room its head leaves: no finding; a corner
    /// that a short piece elsewhere tightens is still found.
    #[test]
    fn a_band_corner_ends_at_the_back_of_its_head() {
        let look = band_look();
        let band = look.band.as_ref().unwrap();
        let (reach, room) = (band.turn_radius() * SMOOTH_EXTENT, crate::looks::band_turn_room(band));
        let tight = |corner: &Corner| corner.reach < corner.full - 1e-9;
        // A last piece of two rails: the corner turns tighter than the band's radius, as far as its head lets it.
        let short = (room - 1.0).floor();
        let end = band_edge("r0", vec![[0.0, 0.0], [100.0, 0.0], [100.0, short]]);
        let corner = band_line(&end.points, band).corners[0];
        assert!(corner.reach < reach - 1.0 && (corner.reach - corner.head_room).abs() < 1e-9, "{corner:?}");
        assert!(!drawn_corners(&end, Some(&look)).iter().any(tight));
        // The curve ends at the back of the head, but for the tail it may run under it.
        let back = crate::looks::band_head_back(band);
        assert!((short - corner.reach - (back - HEAD_TILT * reach)).abs() < 1e-9);
        // A long last piece and a short one before it: the corner's room is its pieces', and the check finds it.
        let jog = band_edge("r1", vec![[0.0, 0.0], [100.0, 0.0], [100.0, 4.0], [0.0, 4.0]]);
        assert!(drawn_corners(&jog, Some(&look)).iter().any(tight));
        // A last piece with room for both: the full radius.
        let long = band_edge("r2", vec![[0.0, 0.0], [100.0, 0.0], [100.0, room + 1.0]]);
        assert!(drawn_corners(&long, Some(&look)).iter().all(|corner| corner.reach == corner.full && corner.full == reach));
    }

    impl EdgeGeometry {
        fn with_points(self, points: Vec<[f64; 2]>) -> EdgeGeometry {
            EdgeGeometry { points, ..self }
        }
    }

    /// The parts of a band: the outline, the head as a polygon of two layers, the line and the head each in the colour
    /// of the canvas and in the fill. The line starts flush at the source and stops under the back of the head; the outline of the
    /// point touches the border of the target.
    #[test]
    fn a_band_is_an_outline_and_a_fill_with_a_whole_head_at_the_border() {
        let look = band_look();
        let band = look.band.as_ref().unwrap();
        let edge = band_edge("r0", vec![[0.0, 0.0], [100.0, 0.0]]);
        let parts = render_band_parts(&edge, band, &edge_attributes(&edge), band_classes("flow", LineStyle::Solid), &Merged::default());
        assert!(parts[0].starts_with(r#"<path data-edge-from="" data-edge-to="" data-edge-id="r0" data-edge-kind="flow" d="M 0 0 L 84.75 0" class="l-flow" style="stroke-width:17"/>"#), "{}", parts[0]);
        // The block head: 2.6 times as wide as the band, as long as the band is wide, its point 2.25 px off the border.
        assert_eq!(parts[1], r#"<polygon data-edge-from="" data-edge-to="" data-edge-id="r0" data-edge-kind="flow" points="83.75,-18.2 97.75,0 83.75,18.2" class="bh-flow" style="stroke-width:3"/>"#);
        assert_eq!(parts[2], r#"<path d="M 0 0 L 84.75 0" class="bu" style="stroke-width:14"/>"#);
        assert!(parts[3].contains(r#"class="bf-flow" style="stroke-width:14""#) && parts[5].contains(r#"class="bhf-flow""#));
        assert!(parts[4].starts_with("<polygon points=") && parts[4].ends_with(r#" class="buh"/>"#), "{}", parts[4]);
        // The outline of the point reaches the border of the target: the point plus the outline is the end.
        assert_eq!(97.75 + BAND_OUTLINE + ARROW_TIP_GAP, 100.0);
    }

    /// Bands of one type that leave one point are one group, drawn as one shape; a band of its own is a group of its
    /// own; the groups go in the order of their first relation, and lines are no band.
    #[test]
    fn a_fan_of_bands_is_one_group() {
        let look = band_look();
        let band = look.band.as_ref();
        let edges = vec![
            band_edge("solo", vec![[0.0, 100.0], [100.0, 100.0]]),
            band_edge("up", vec![[0.0, 0.0], [50.0, 0.0], [50.0, -60.0], [100.0, -60.0]]),
            band_edge("line", vec![[0.0, 0.0], [100.0, 0.0]]),
            band_edge("down", vec![[0.0, 0.0], [50.0, 0.0], [50.0, 60.0], [100.0, 60.0]]),
        ];
        let bands = [band, band, None, band];
        assert_eq!(band_groups(&edges, &bands), [vec![0], vec![1, 3]]);
        let typed = vec![Some(look.clone()), Some(look.clone()), None, Some(look.clone())];
        let group = render_band_group(&[1, 3], &edges, &bands, &typed, &[], None);
        // Both outlines first, then the fills: no outline lies over the fill of the other branch.
        let last_outline = group.rfind(r#"class="l-flow""#).unwrap();
        let first_fill = group.find(r#"class="bf-flow""#).unwrap();
        assert!(group.starts_with(r#"<g class="band">"#) && last_outline < first_fill);
        assert!(!group.contains("band-shadow"));
        // With a shadow: a filter of its own around the group and the outline as its silhouette.
        let shadowed = render_band_group(&[0], &edges, &bands, &typed, &[], Some((&[[0.2, 1.5, 0.5, 2.0]], 0)));
        assert!(shadowed.contains(r#"<filter id="band-shadow-0" filterUnits="userSpaceOnUse""#), "{shadowed}");
        assert!(shadowed.contains(r#"<g class="band-shadow" filter="url(#band-shadow-0)"><path d="#));
        // A dashed band casts none.
        let dashed = vec![EdgeGeometry { line: LineStyle::Dashed, ..edges[0].clone() }];
        assert!(!render_band_group(&[0], &dashed, &[band], &typed[..1], &[], Some((&[[0.2, 1.5, 0.5, 2.0]], 0))).contains("band-shadow"));
    }

    /// No outline parts a head from its body. The outline of a head lies under every fill, its own band's too, after a
    /// turn or straight alike; a body whose last corner runs under its head ends square to it, so at any turn both
    /// corners of its end lie under the back of the head and its fill hides the outline there across the whole band.
    #[test]
    fn a_head_joins_its_body_after_a_turn_and_straight() {
        let look = band_look();
        let band = look.band.as_ref();
        let shape = band.expect("a band");
        let typed = vec![Some(look.clone())];
        // From the shortest last piece the routing keeps — the back of the head off the turning band by half the band
        // and its outline — to one whose corner ends before the head, and a band without a turn.
        let shortest = band_head_back(shape) + shape.half_extent();
        let lengths = [shortest, 30.0, 36.0, 44.0, 80.0];
        let edges = lengths.iter().map(|&length| vec![[0.0, 0.0], [100.0, 0.0], [100.0, length]]).chain([vec![[100.0, -100.0], [100.0, 80.0]]]);
        for points in edges {
            let end_y = points[points.len() - 1][1];
            let group = render_band_group(&[0], &[band_edge("r", points)], &[band], &typed, &[], None);
            assert!(group.find(r#"class="bh-flow""#).unwrap() < group.find(r#"class="bf-flow""#).unwrap(), "{group}");
            let fill = group.split("<path").find(|part| part.contains(r#"class="bf-flow""#)).expect("a fill");
            let path = fill.split(r#" d=""#).nth(1).and_then(|rest| rest.split('"').next()).expect("a path");
            let numbers: Vec<f64> = path.split(' ').filter_map(|word| word.parse().ok()).collect();
            let [before, end] = [[numbers[numbers.len() - 4], numbers[numbers.len() - 3]], [numbers[numbers.len() - 2], numbers[numbers.len() - 1]]];
            // The head points down: its back lies across the band this far above the end of the line.
            let back = end_y - (band_head_back(shape) - BAND_OUTLINE);
            let tilt = (end[0] - before[0]).abs() / (end[0] - before[0]).hypot(end[1] - before[1]);
            assert!(end[1] - back - shape.width / 2.0 * tilt >= 0.0, "the end of {path} leaves the head at {back}");
        }
    }

    /// The hover draws the lit members of a group again over it in the order of the group's parts, and finds the
    /// relation of a part in the colour of the canvas, which carries none, in the part just after it: the fill of the
    /// same piece — the line after the line, the head after the head —, with a head just after a turn or without.
    #[test]
    fn a_canvas_part_of_a_band_stands_just_before_its_fill() {
        let look = band_look();
        let band = look.band.as_ref();
        let edges = vec![
            band_edge("tight", vec![[0.0, 0.0], [100.0, 0.0], [100.0, 20.0]]),
            band_edge("roomy", vec![[0.0, 0.0], [100.0, 0.0], [100.0, 80.0]]),
        ];
        let typed = vec![Some(look.clone()), Some(look.clone())];
        let group = render_band_group(&[0, 1], &edges, &[band, band], &typed, &[], None);
        let inner = group.strip_prefix(r#"<g class="band">"#).and_then(|rest| rest.strip_suffix("</g>")).expect("a group");
        let parts: Vec<&str> = inner.split_inclusive("/>").collect();
        let canvas: Vec<usize> = (0..parts.len()).filter(|&at| parts[at].contains(r#" class="bu" "#) || parts[at].contains(r#" class="buh""#)).collect();
        assert_eq!(canvas.len(), 4, "{group}");
        for at in canvas {
            let (part, next) = (parts[at], parts[at + 1]);
            assert!(!part.contains("data-edge-id"), "{part}");
            let fill = if part.starts_with("<path") { r#"class="bf-flow""# } else { r#"class="bhf-flow""# };
            assert!(next.contains("data-edge-id=") && next.contains(fill), "{part} {next}");
        }
    }

    /// The word of a signal on a band: inside a band wide enough, level with the dot and behind it; beside a narrow
    /// one, clear of its outline.
    #[test]
    fn a_signal_word_keeps_off_the_outline_of_a_band() {
        let look = band_look();
        let wide = look.band.as_ref().unwrap();
        let narrow = BandShape { width: 8.0, ..wide.clone() };
        let across = [[0.0, 0.0], [100.0, 0.0]];
        let down = [[0.0, 0.0], [0.0, 100.0]];
        assert_eq!(band_word_place(wide, &across, 0, 20.0, false), [-20.0, SIGNAL_WORD_LEVEL]);
        assert_eq!(band_word_place(wide, &across, 0, 20.0, true), [20.0, SIGNAL_WORD_LEVEL]);
        let [_, below] = band_word_place(&narrow, &across, 0, 20.0, false);
        assert!(below - SIGNAL_WORD_FONT > narrow.half_extent(), "{below}");
        let [aside, _] = band_word_place(wide, &down, 0, 20.0, false);
        assert_eq!(aside, wide.half_extent() + 20.0);
    }
}
