//! The label passes in pixels, after the lines are drawn: a band's label settled inside its band or beside it, the
//! labels of relations that run on as one line shown once, and with `render.band_labels_clean` every label moved to a
//! clean place by the label rule — centred on its gap, wrapped another way — when it has none. They read the picture's
//! lines, nodes, frames and heads as the label rule does (`labels::LabelRoom`).

use crate::graph::DiagramGraph;
use crate::picture::{EdgeGeometry, FrameGeometry, NodeGeometry};
use crate::pixels::{Area, EPSILON, grown, meets, overlaps, piece_area, round};
use crate::settings::RenderSettings;
use crate::sizes::RailSizes;
use crate::spec::DiagramSpec;
use std::collections::BTreeMap;
use crate::text;

/// Two pieces on lines nearer than this, overlapping along by more, lie on one line — a shared trunk —, pixels.
const SHARED_PIECE_PIXELS: f64 = 0.5;

/// A head a line draws, as the room of the labels sees it: the corners of its shape in the picture and how far its
/// stroke reaches past them, pixels (`geometry::drawn_heads`).
pub(crate) type DrawnHead = (Vec<[f64; 2]>, f64);

/// The label of a band stands inside the band's body when its text fits there, on a straight piece along which it
/// reads, kept from the source and from the back of the head by `clearance`, in the middle of the free room along the
/// piece nearest to where it stood; it
/// takes the inside of the head only when the text does not fit in the body before the head, as far into the head as
/// the head is still higher than the text. Otherwise it stands beside the band clear of its outline and its head by
/// `clearance`, its text measured; never across them, nor across another band of its look. Beside, it keeps its place
/// when it lies over nothing there; else it takes the nearest free room beside any piece of its band, on either side,
/// where it lies over nothing — no line, frame border or title, node or label, so it needs no plate
/// (`svg::label_lies_over`) —, and stands in the middle of that room along the piece; only when there is none, a
/// place with a plate. The lines of a band move after the labels are placed — the multiport spaces the lanes of a port
/// —, so the label is settled on the band as drawn. A new place on a node with its volume or on another label is not
/// taken. `volumes`: how far the volume of each node reaches past its face as it is drawn, `[right, down]`, pixels.
pub(crate) fn settle_band_labels(
    edges: &mut [EdgeGeometry],
    nodes: &[NodeGeometry],
    volumes: &[[f64; 2]],
    frames: &[FrameGeometry],
    spec: &DiagramSpec,
    settings: &RenderSettings,
    clearance: f64,
) {
    for index in 0..edges.len() {
        let Some(band) = crate::looks::relation_look(spec, index, &settings.node_types).and_then(|look| look.band) else { continue };
        let (Some(label), points) = (&edges[index].label, &edges[index].points) else { continue };
        if points.len() < 2 {
            continue;
        }
        let text = label.text_box.clone();
        let area: Area = text.area();
        // The text of the label without the room of its plate.
        let (text_width, text_height) = ((text.width - 2.0 * text::EDGE_LABEL_SIDE_PAD).max(0.0), text::edge_label_text_height(text.height));
        let words = |area: &Area| -> Area {
            let [x, y] = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
            [x - text_width / 2.0, y - text_height / 2.0, x + text_width / 2.0, y + text_height / 2.0]
        };
        // The straight pieces of the band, the last one up to the back of its head, and the box of the head.
        let last = points.len() - 1;
        let head_back = crate::looks::band_head_back(&band);
        let (end, before) = (points[last], points[last - 1]);
        let piece = (end[0] - before[0]).hypot(end[1] - before[1]);
        let direction = if piece > 0.0 { [(end[0] - before[0]) / piece, (end[1] - before[1]) / piece] } else { [0.0; 2] };
        let back = [end[0] - direction[0] * head_back, end[1] - direction[1] * head_back];
        let spread = band.head_half_extent();
        let head: Area = [
            end[0].min(back[0]) - spread * direction[1].abs(),
            end[1].min(back[1]) - spread * direction[0].abs(),
            end[0].max(back[0]) + spread * direction[1].abs(),
            end[1].max(back[1]) + spread * direction[0].abs(),
        ];
        let headed = band.head.is_some();
        let pieces: Vec<([f64; 2], [f64; 2])> =
            points.windows(2).enumerate().map(|(at, pair)| (pair[0], if at + 1 == last && headed { back } else { pair[1] })).collect();
        let half = band.half_extent();
        let outline = |(a, b): &([f64; 2], [f64; 2])| piece_area(*a, *b, half);
        // How far past the back of the head the text may go inside it: while the head is higher than the text by
        // its outline on each side.
        let into_head = match headed {
            true => {
                let opening = band.width * crate::looks::BAND_HEAD_ACROSS / 2.0;
                (band.head_length() * (1.0 - (text_height / 2.0 + crate::looks::BAND_OUTLINE) / opening)).max(0.0) + crate::looks::BAND_OUTLINE
            }
            false => 0.0,
        };
        let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        // A node with its volume: the tile or the cards it shows past its face. The box of the label keeps the overlap
        // margin off it, as every label drawn.
        let node_boxes: Vec<Area> = nodes
            .iter()
            .zip(volumes)
            .map(|(node, &[right, down])| {
                let [x0, y0, x1, y1] = node.area();
                [x0, y0, x1 + right, y1 + down]
            })
            .collect();
        let others: Vec<Area> = edges
            .iter()
            .enumerate()
            .filter(|&(other, _)| other != index)
            .filter_map(|(_, edge)| edge.label.as_ref().map(|label| label.text_box.area()))
            .chain(node_boxes.iter().copied())
            .collect();
        let margin = settings.label_overlap_margin_pixels;
        // The outlines of the bands of other looks, which no new place meets.
        let foreign: Vec<Area> = band_outlines(edges, spec, settings, |other| other != index && edges[other].kind != edges[index].kind);
        let at = |x: f64, y: f64| -> Area { [x, y, x + text.width, y + text.height] };
        // How far from each end of a piece its body runs straight before it turns.
        let turn = band.turn_radius();
        let turns = |place: usize| [if place > 0 { turn } else { 0.0 }, if place + 1 < last { turn } else { 0.0 }];
        // The runs of shifts along `axis` — 0 for x, 1 for y — at which a place passes every check, the middle of
        // the place kept between `low` and `high`.
        let runs = |place: &Area, axis: usize, low: f64, high: f64, checks: &[(&[Area], bool, f64)]| -> Vec<[f64; 2]> {
            let across = across_of(axis);
            let middle = (place[axis] + place[axis + 2]) / 2.0;
            let mut blocked: Vec<[f64; 2]> = Vec::new();
            for (things, alone, keep) in checks {
                let tested = grown(if *alone { words(place) } else { *place }, *keep);
                for thing in things.iter().filter(|thing| tested[across] < thing[across + 2] && thing[across] < tested[across + 2]) {
                    blocked.push([thing[axis] - tested[axis + 2], thing[axis + 2] - tested[axis]]);
                }
            }
            blocked.sort_by(|p, q| p[0].total_cmp(&q[0]));
            let (mut from, to) = (low - middle, high - middle);
            let mut runs = Vec::new();
            for [start, end] in blocked {
                if start > from && from <= to {
                    runs.push([from, start.min(to)]);
                }
                from = from.max(end);
            }
            if from <= to {
                runs.push([from, to]);
            }
            runs
        };
        // The lines of the relations drawn as lines: the text inside a band keeps off where they cross it.
        let lines: Vec<Area> = edges
            .iter()
            .enumerate()
            .filter(|&(other, _)| crate::looks::relation_look(spec, other, &settings.node_types).and_then(|look| look.band).is_none())
            .flat_map(|(_, edge)| edge.points.windows(2).map(|pair| crate::looks::line_rect(pair[0], pair[1])))
            .collect();
        // With `band_labels_clean`, where a band of its look turns onto a straight piece of this one — joins the trunk
        // they share —: the text inside keeps off that turn as off its own.
        let joins: Vec<Area> = match settings.band_labels_clean {
            true => edges
                .iter()
                .enumerate()
                .filter(|&(other, edge)| other != index && edge.kind == edges[index].kind)
                .flat_map(|(_, edge)| edge.points.windows(3).map(|three| (three[0], three[1], three[2])).collect::<Vec<_>>())
                .filter(|(before, corner, after)| (before[0] == corner[0]) != (corner[0] == after[0]))
                .map(|(_, corner, _)| [corner[0] - turn - half, corner[1] - turn - half, corner[0] + turn + half, corner[1] + turn + half])
                .collect(),
            false => Vec::new(),
        };
        // The frame borders: the box inside keeps its share of the clearance off them, as every label drawn.
        let borders: Vec<Area> = frames
            .iter()
            .flat_map(|frame| {
                let (left, top, right, bottom) = (frame.x, frame.y, frame.x + frame.width, frame.y + frame.height);
                [[left, top, right, top], [left, bottom, right, bottom], [left, top, left, bottom], [right, top, right, bottom]]
            })
            .collect();
        let crossed: Vec<(&[Area], bool, f64)> =
            vec![(&others, true, 0.0), (&node_boxes, false, margin), (&foreign, true, 0.0), (&lines, true, settings.label_overlap_margin_pixels), (&joins, true, 0.0)];
        let border_keep = clearance * crate::routing::labels::BORDER_SHARE;
        let bordered: Vec<(&[Area], bool, f64)> = crossed.iter().copied().chain(std::iter::once((borders.as_slice(), false, border_keep))).collect();
        let off_borders = |place: &Area| {
            let tested = grown(*place, border_keep);
            !borders.iter().any(|border| tested[0] < border[2] && border[0] < tested[2] && tested[1] < border[3] && border[1] < tested[3])
        };
        // Inside: on a horizontal piece, the text kept from the ends of the body; the last piece with the inside of
        // the head when the body alone is too short. The piece nearest the label first; on it, the middle of the free
        // room nearest to where the label stood, clear of labels, nodes, bands of other looks and the lines across.
        // A stretch of a piece another relation's line runs along on one line with — a trunk shared with it: a label
        // there may be read as that relation's. A fan's own label shares its trunk with the fan. Each stretch as the
        // body of the band along it.
        let fan_label = spec.relations[index].label.is_none();
        let stretches: Vec<Vec<Area>> = pieces
            .iter()
            .map(|(a, b)| {
                let horizontal = a[1] == b[1];
                let (line, low, high) = if horizontal { (a[1], a[0].min(b[0]), a[0].max(b[0])) } else { (a[0], a[1].min(b[1]), a[1].max(b[1])) };
                edges
                    .iter()
                    .enumerate()
                    .filter(|&(other, _)| other != index && !(fan_label && edges[other].fan.is_some() && edges[other].fan == edges[index].fan))
                    .flat_map(|(_, other)| other.points.windows(2).map(|pair| (pair[0], pair[1])).collect::<Vec<_>>())
                    .filter_map(|(c, d)| {
                        let along = (c[1] == d[1]) == horizontal;
                        let (other_line, other_low, other_high) = if horizontal { (c[1], c[0].min(d[0]), c[0].max(d[0])) } else { (c[0], c[1].min(d[1]), c[1].max(d[1])) };
                        let (from, to) = (low.max(other_low), high.min(other_high));
                        (along && (other_line - line).abs() < SHARED_PIECE_PIXELS && to - from > SHARED_PIECE_PIXELS).then(|| match horizontal {
                            true => [from, line - half, to, line + half],
                            false => [line - half, from, line + half, to],
                        })
                    })
                    .collect()
            })
            .collect();
        let shared: Vec<bool> = stretches.iter().map(|stretches| !stretches.is_empty()).collect();
        // With `own`, the text keeps off the stretches shared with other relations: a piece shared for a part holds it
        // on the part its relation has alone.
        let inside = |only: &dyn Fn(usize) -> bool, own: bool| -> Option<Area> {
            // The box of the label comes rounded at both corners: its text may measure a hundredth over.
            if text_height > band.width + EPSILON {
                return None;
            }
            let mut along: Vec<(usize, &([f64; 2], [f64; 2]))> = pieces.iter().enumerate().filter(|(place, (a, b))| a[1] == b[1] && only(*place)).collect();
            let distance = |(a, b): &([f64; 2], [f64; 2])| (centre[1] - a[1]).abs() + (centre[0] - centre[0].clamp(a[0].min(b[0]), a[0].max(b[0]))).abs();
            along.sort_by(|p, q| distance(p.1).total_cmp(&distance(q.1)));
            along.into_iter().find_map(|(place, (a, b))| {
                let stretch = stretches[place].as_slice();
                let forward = b[0] >= a[0];
                let [start, end] = turns(place);
                let (before, after) = if forward { (start, end) } else { (end, start) };
                let (low, high) = (a[0].min(b[0]) + before + clearance + text_width / 2.0, a[0].max(b[0]) - after - clearance - text_width / 2.0);
                // Too long for the body: as near the source as the clearance lets it, and its box off the node at the
                // source, into the head no further.
                let (low, high) = match (low <= high, place + 1 == pieces.len() && headed) {
                    (true, _) => (low, high),
                    (false, true) if forward => {
                        let low = low.max(a[0].min(b[0]) + before + text.width / 2.0);
                        (low, low.min(a[0].max(b[0]) + into_head - text_width / 2.0))
                    }
                    (false, true) => {
                        let high = high.min(a[0].max(b[0]) - before - text.width / 2.0);
                        (high.max(a[0].min(b[0]) - into_head + text_width / 2.0), high)
                    }
                    (false, false) => return None,
                };
                if low > high {
                    return None;
                }
                // The free room along the piece nearest to where the label stood, the text in its middle; where that
                // place meets a frame border, the free room between the borders.
                let place = at(centre[0].clamp(low, high) - text.width / 2.0, a[1] - text.height / 2.0);
                let middle = |checks: &[(&[Area], bool, f64)]| {
                    runs(&place, 0, low, high, checks).into_iter().min_by(|p, q| 0.0f64.clamp(p[0], p[1]).abs().total_cmp(&0.0f64.clamp(q[0], q[1]).abs())).map(
                        |[from, to]| {
                            let shift = (from + to) / 2.0;
                            [place[0] + shift, place[1], place[2] + shift, place[3]]
                        },
                    )
                };
                let kept = own.then_some((stretch, true, 0.0));
                let crossed: Vec<(&[Area], bool, f64)> = crossed.iter().copied().chain(kept).collect();
                let bordered: Vec<(&[Area], bool, f64)> = bordered.iter().copied().chain(kept).collect();
                middle(&crossed).filter(off_borders).or_else(|| middle(&bordered))
            })
        };
        // The other bands of its own look: the text inside may lie on the trunk they share, a place beside meets none.
        let kin: Vec<Area> = band_outlines(edges, spec, settings, |other| other != index && edges[other].kind == edges[index].kind);
        // Its text kept off its own band, its head and the bands of its look; the place off the bands of other looks.
        let clear = |area: &Area| {
            let grown = grown(words(area), clearance);
            !meets(&grown, &head, 0.0)
                && pieces.iter().all(|piece| !meets(&grown, &outline(piece), 0.0))
                && !kin.iter().any(|other| meets(&grown, other, 0.0))
                && !foreign.iter().any(|other| meets(area, other, 0.0))
        };
        // What a label beside its band would lie over, and so need a plate: as `svg::label_lies_over` finds it.
        let under: Vec<Area> = edges
            .iter()
            .flat_map(|edge| edge.points.windows(2).map(|pair| crate::looks::line_rect(pair[0], pair[1])))
            .chain(frames.iter().flat_map(|frame| {
                let (left, top, right, bottom) = (frame.x, frame.y, frame.x + frame.width, frame.y + frame.height);
                [[left, top], [right, top], [right, bottom], [left, bottom], [left, top]]
                    .windows(2)
                    .map(|pair| crate::looks::line_rect(pair[0], pair[1]))
                    .collect::<Vec<_>>()
            }))
            .chain(frames.iter().map(|frame| frame.title.area()))
            .chain(others.iter().copied())
            .collect();
        let bare = |area: &Area| {
            let grown = grown(*area, settings.label_overlap_margin_pixels);
            !under.iter().any(|other| overlaps(grown, *other))
        };
        let own: Vec<Area> = pieces.iter().map(outline).collect();
        let heads = [head];
        // The checks of a place beside the band, each a set of things, whether the text alone or the whole box is
        // kept off them, and by how much: what `clear` checks, no node and no label; with `plateless`, what `bare` checks too.
        let checks = |plateless: bool| -> Vec<(&[Area], bool, f64)> {
            let mut checks: Vec<(&[Area], bool, f64)> =
                vec![(&own, true, clearance), (&heads, true, clearance), (&kin, true, clearance), (&foreign, false, 0.0), (&others, false, 0.0), (&node_boxes, false, margin)];
            if plateless {
                checks.push((&under, false, settings.label_overlap_margin_pixels));
            }
            checks
        };
        // The free room beside the band nearest to where the label stood, and the label in its middle: beside every
        // straight piece, on either side, off the outline — or off the head — by the clearance, every run along the
        // piece where the place passes the checks.
        let nearest = |plateless: bool, only: &dyn Fn(usize) -> bool| -> Option<Area> {
            let checks = checks(plateless);
            let mut best: Option<(f64, Area)> = None;
            for (a, b) in pieces.iter().enumerate().filter(|&(place, _)| only(place)).map(|(_, piece)| piece) {
                let horizontal = a[1] == b[1];
                let (axis, low, high) = match horizontal {
                    true => (0, a[0].min(b[0]), a[0].max(b[0])),
                    false => (1, a[1].min(b[1]), a[1].max(b[1])),
                };
                let rooms = if headed { vec![half + clearance, spread + clearance] } else { vec![half + clearance] };
                for room in rooms {
                    for before in [true, false] {
                        let place = match (horizontal, before) {
                            (true, true) => at(area[0], a[1] - room - text.height),
                            (true, false) => at(area[0], a[1] + room),
                            (false, true) => at(a[0] - room - text.width, area[1]),
                            (false, false) => at(a[0] + room, area[1]),
                        };
                        let aside = ((place[across_of(axis)] + place[across_of(axis) + 2]) / 2.0 - centre[across_of(axis)]).abs();
                        for [from, to] in runs(&place, axis, low, high, &checks) {
                            let distance = aside.hypot(0.0f64.clamp(from, to));
                            if best.is_none_or(|(nearest, _)| distance < nearest) {
                                let mut moved = place;
                                moved[axis] += (from + to) / 2.0;
                                moved[axis + 2] += (from + to) / 2.0;
                                best = Some((distance, moved));
                            }
                        }
                    }
                }
            }
            best.map(|(_, place)| place)
        };
        // Beside the band: where it stands when that is clear and lies over nothing; else in the middle of the nearest
        // free room over nothing; else where it stands when that is clear; else in the middle of the nearest free room.
        let beside = || {
            if clear(&area) && bare(&area) {
                return Some(area);
            }
            nearest(true, &|_| true).or_else(|| clear(&area).then_some(area)).or_else(|| nearest(false, &|_| true))
        };
        // With `band_labels_clean` a piece of its own first, inside then beside, over nothing; a shared piece after.
        let own_piece = |place: usize| !shared[place];
        let placed = match settings.band_labels_clean {
            true => inside(&|_| true, true).or_else(|| nearest(true, &own_piece)).or_else(|| inside(&|_| true, false)).or_else(beside),
            false => inside(&|_| true, false).or_else(beside),
        };
        if let Some([x, y, ..]) = placed {
            let label = edges[index].label.as_mut().expect("a label");
            label.text_box.x = round(x);
            label.text_box.y = round(y);
        }
    }
}

/// The other axis of a rectangle: 1 for 0, 0 for 1.
fn across_of(axis: usize) -> usize {
    1 - axis
}

/// The outlines of the bands `chosen` picks, pixels: every straight piece reaching the band's outline across its line,
/// and the box of its head.
fn band_outlines(edges: &[EdgeGeometry], spec: &DiagramSpec, settings: &RenderSettings, chosen: impl Fn(usize) -> bool) -> Vec<[f64; 4]> {
    let mut outlines = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        let Some(band) = crate::looks::relation_look(spec, index, &settings.node_types).and_then(|look| look.band) else { continue };
        if !chosen(index) {
            continue;
        }
        let (half, spread) = (band.half_extent(), band.head_half_extent());
        outlines.extend(edge.points.windows(2).map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            [a[0].min(b[0]) - half, a[1].min(b[1]) - half, a[0].max(b[0]) + half, a[1].max(b[1]) + half]
        }));
        if let (Some(end), Some(before), Some(_)) = (edge.points.last(), edge.points.iter().rev().nth(1), band.head.as_ref()) {
            let (x, y) = (end[0] - before[0], end[1] - before[1]);
            let (x, y) = (x.signum(), y.signum());
            let back = [end[0] - x * crate::looks::band_head_back(&band), end[1] - y * crate::looks::band_head_back(&band)];
            outlines.push([
                end[0].min(back[0]) - spread * y.abs(),
                end[1].min(back[1]) - spread * x.abs(),
                end[0].max(back[0]) + spread * y.abs(),
                end[1].max(back[1]) + spread * x.abs(),
            ]);
        }
    }
    outlines
}

/// What the labels of a picture keep clear of, as `labels::LabelRoom` reads it, pixels: the straight pieces of every
/// line with the half of its body — `halves`, by relation; a band as wide as its outline (`shapes`), as
/// `multiport::band_overlaps` reads it —, the node boxes, the frame titles, every head drawn — of a band or a line, by
/// its shape (`lines::head_shapes`) —, and the walls: the borders of the frames and the separators and rules of the
/// grid's table, which a label keeps clear of as of any border and which bound the gaps a label is centred in.
pub(crate) struct PictureRoom {
    pub lines: Vec<crate::routing::labels::RoomLine>,
    pub nodes: Vec<Area>,
    pub titles: Vec<Area>,
    pub heads: Vec<crate::routing::labels::HeadShape>,
    pub borders: Vec<crate::routing::labels::RoomLine>,
}

pub(crate) fn picture_room(edges: &[EdgeGeometry], nodes: &[NodeGeometry], frames: &[FrameGeometry], grid: Option<&crate::picture::GridGeometry>, halves: &[f64], shapes: &[Option<crate::looks::BandShape>], heads: &[DrawnHead]) -> PictureRoom {
    use crate::routing::labels::RoomLine;
    let bands: Vec<bool> = (0..edges.len()).map(|edge| shapes.get(edge).is_some_and(Option::is_some)).collect();
    let halves: Vec<f64> = (0..edges.len())
        .map(|edge| {
            let body = halves.get(edge).copied().unwrap_or(0.0);
            shapes.get(edge).and_then(Option::as_ref).map_or(body, |shape| body.max(shape.half_extent()))
        })
        .collect();
    let lines = edges
        .iter()
        .enumerate()
        .flat_map(|(edge, line)| line.points.windows(2).map(move |pair| (edge, pair[0], pair[1])))
        .filter(|&(_, a, b)| (a[0] == b[0]) != (a[1] == b[1]))
        .map(|(edge, a, b)| RoomLine::of(edge, a, b, halves[edge], bands[edge]))
        .collect();
    let borders = frames
        .iter()
        .flat_map(|frame| {
            let (left, top, right, bottom) = (frame.x, frame.y, frame.x + frame.width, frame.y + frame.height);
            [([left, top], [right, top]), ([left, bottom], [right, bottom]), ([left, top], [left, bottom]), ([right, top], [right, bottom])]
        })
        .map(|(a, b)| RoomLine::of(usize::MAX, a, b, 0.0, false))
        .chain(grid.iter().flat_map(|grid| grid.separators.iter().chain(&grid.rules)).map(|line| RoomLine::of(usize::MAX, line.points[0], line.points[1], 0.0, false)))
        .collect();
    let titles = frames.iter().filter(|frame| frame.title.width > 0.0 && !frame.cell).map(|frame| frame.title.area());
    PictureRoom {
        lines,
        nodes: nodes.iter().map(|node| node.area()).collect(),
        titles: titles.collect(),
        heads: heads.iter().map(|(corners, reach)| crate::routing::labels::HeadShape { corners: corners.clone(), reach: *reach }).collect(),
        borders,
    }
}

/// How far past the end of a piece a visible element may stand and still bound the gap the piece crosses, pixels: a
/// line ends on the border of its node.
const GAP_END_TOLERANCE: f64 = 1.0;

/// By piece of `lines`: a piece of the label of relation `edge`'s own — its relation's, or, for the shared label of a
/// fan the relation carries (`graph::DiagramEdge::has_label` false), its fan's, or, for the label of a bundle
/// (`label_bundles`, `bundle` its relations), the bundle's. A line of another relation on one with them, a trunk they
/// share, is not: beside it the label may be read as that relation's. As the placer on the grid tells them apart
/// (`labels::place_labels`).
pub(crate) fn own_lines(graph: &DiagramGraph, edges: &[EdgeGeometry], edge: usize, bundle: &[usize], lines: &[crate::routing::labels::RoomLine]) -> Vec<bool> {
    let shared = !graph.edges[edge].has_label();
    let fan = |other: usize| {
        other == edge
            || bundle.contains(&other)
            || shared && edges[edge].fan.as_ref().is_some_and(|fan| edges.get(other).is_some_and(|line| line.fan.as_ref() == Some(fan)))
    };
    lines.iter().map(|piece| fan(piece.edge)).collect()
}

/// By relation, the relations of its label bundle, itself among them, in their order; empty for a relation of none.
/// Relations of one look (`LineKey::compatible` at the node they share) that meet at one point of a node, all into it
/// or all out of it, and carry one label word for word — text and technology, a step number too —, run on from
/// there as one line or one band: one label names them all. The first of them that has its label drawn keeps it, the
/// others show none (`drop_bundled_labels`), and it stands as their trunk's label, as a fan's shared label does
/// (`own_lines`). Judged by pairs: two of them join where the stretch the pair shares from their common end holds
/// that label — a straight piece of it at least as long as the label along it, its width beside a horizontal piece,
/// its height beside a vertical one, the narrower copy's, and `margin` at both ends —; the pairs so joined make one
/// bundle each, linked through a member they share; every other keeps its own label beside its own branch. So of
/// three lines into one point, two that climb one riser show their label once and a third that meets them only on
/// the stub into the node keeps its own. A relation joins one bundle at most: the larger group first, then the one of
/// the first relation.
pub(crate) fn label_bundles(graph: &DiagramGraph, keys: &[Option<crate::looks::LineKey>], edges: &[EdgeGeometry], margin: f64) -> Vec<Vec<usize>> {
    type Point = (u64, u64);
    let mut candidates: BTreeMap<(usize, bool, Point, usize), Vec<usize>> = BTreeMap::new();
    let plain = None;
    let key = |edge: usize| keys.get(edge).unwrap_or(&plain);
    for (index, edge) in graph.edges.iter().enumerate() {
        let points = &edges[index].points;
        if !edge.has_label() || edge.source == edge.target || points.len() < 2 {
            continue;
        }
        // The first relation of the same words: the text of the bundle.
        let text = (0..=index).find(|&other| graph.edges[other].label == edge.label && graph.edges[other].technology == edge.technology).expect("itself");
        for leaving in [true, false] {
            let (node, end) = if leaving { (edge.source, points[0]) } else { (edge.target, points[points.len() - 1]) };
            candidates.entry((node, leaving, (end[0].to_bits(), end[1].to_bits()), text)).or_default().push(index);
        }
    }
    // Within one end and one text, the relations of one look.
    let mut groups: Vec<(Vec<usize>, bool)> = Vec::new();
    for ((_, leaving, _, _), mut members) in candidates {
        while let Some(&first) = members.first() {
            let (group, rest): (Vec<usize>, Vec<usize>) = members.iter().partition(|&&other| crate::looks::LineKey::compatible(key(first), key(other), leaving));
            if group.len() >= 2 {
                groups.push((group, leaving));
            }
            members = rest;
        }
    }
    groups.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    let mut bundles = vec![Vec::new(); graph.edges.len()];
    for (group, leaving) in groups {
        let free: Vec<usize> = group.into_iter().filter(|&edge| bundles[edge].is_empty()).collect();
        // By member of `free`, the first member its held pairs link it to: the bundle it joins.
        let mut owner: Vec<usize> = (0..free.len()).collect();
        let root = |owner: &[usize], mut at: usize| {
            while owner[at] != at {
                at = owner[at];
            }
            at
        };
        for first in 0..free.len() {
            for second in first + 1..free.len() {
                if shared_stretch_holds(&[free[first], free[second]], leaving, edges, margin) {
                    let (a, b) = (root(&owner, first), root(&owner, second));
                    owner[a.max(b)] = a.min(b);
                }
            }
        }
        for at in 0..free.len() {
            let bundle: Vec<usize> = (0..free.len()).filter(|&other| root(&owner, other) == root(&owner, at)).map(|other| free[other]).collect();
            if bundle.len() >= 2 {
                bundles[free[at]] = bundle;
            }
        }
    }
    bundles
}

/// Whether the stretch the routes of `members` share from their common end — their source when `leaving`, else their
/// target — holds their label: a straight piece of it as long as the label along it and `margin` at both ends. The
/// narrowest of the members' drawn labels along the piece; none drawn — the bundle stands as found.
fn shared_stretch_holds(members: &[usize], leaving: bool, edges: &[EdgeGeometry], margin: f64) -> bool {
    let labels: Vec<&crate::picture::EdgeLabelGeometry> = members.iter().filter_map(|&edge| edges[edge].label.as_ref()).collect();
    if labels.is_empty() {
        return true;
    }
    let routes: Vec<Vec<[f64; 2]>> = members
        .iter()
        .map(|&edge| match leaving {
            true => edges[edge].points.clone(),
            false => edges[edge].points.iter().rev().copied().collect(),
        })
        .collect();
    let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < SHARED_PIECE_PIXELS && (a[1] - b[1]).abs() < SHARED_PIECE_PIXELS;
    let shortest = routes.iter().map(Vec::len).min().unwrap_or(0);
    for at in 0..shortest.saturating_sub(1) {
        let start = routes[0][at];
        if !routes.iter().all(|route| same(route[at], start)) {
            return false;
        }
        let steps: Vec<[f64; 2]> = routes.iter().map(|route| [route[at + 1][0] - start[0], route[at + 1][1] - start[1]]).collect();
        let horizontal = steps[0][1].abs() < SHARED_PIECE_PIXELS;
        let [along, across] = if horizontal { [0, 1] } else { [1, 0] };
        let one_way = steps.iter().all(|step| step[across].abs() < SHARED_PIECE_PIXELS && step[along] * steps[0][along] > 0.0);
        if !one_way {
            return false;
        }
        let length = steps.iter().map(|step| step[0].abs() + step[1].abs()).fold(f64::INFINITY, f64::min);
        let extent = labels.iter().map(|label| if horizontal { label.text_box.width } else { label.text_box.height }).fold(f64::INFINITY, f64::min);
        if length >= extent + 2.0 * margin {
            return true;
        }
        if !routes.iter().all(|route| same(route[at + 1], routes[0][at + 1])) {
            return false;
        }
    }
    false
}

/// Of every label bundle (`label_bundles`), the first relation with its label drawn keeps it; the others show none,
/// and the label kept stands for them — and for what their labels stood for.
pub(crate) fn drop_bundled_labels(edges: &mut [EdgeGeometry], bundles: &[Vec<usize>]) {
    for bundle in bundles.iter().filter(|bundle| !bundle.is_empty()) {
        let Some(&keeper) = bundle.iter().find(|&&edge| edges[edge].label.is_some()) else { continue };
        let mut stands_for = Vec::new();
        for &edge in bundle.iter().filter(|&&edge| edge != keeper) {
            stands_for.push(edges[edge].id.clone());
            stands_for.extend(edges[edge].label.take().into_iter().flat_map(|label| label.stands_for));
        }
        let own = edges[keeper].id.clone();
        if let Some(label) = edges[keeper].label.as_mut() {
            for id in stands_for {
                if id != own && !label.stands_for.contains(&id) {
                    label.stands_for.push(id);
                }
            }
        }
    }
}

/// The place of the label at `area` centred in the visible gap beside its line. Of its own lines (`own`), the straight
/// piece it stands beside — the nearest whose span holds its middle, within `ambiguity` of its body —; across it, the
/// strip from the line to the far side of the label; along it, the nearest visible element across that strip on
/// either side of the label's middle — a node box, a frame title, a frame border or a divider of a table's grid —;
/// when both lie on the piece, the area moved along it so that its middle is the middle of that gap, then the same
/// place on the far side of the line. None when the piece turns or ends short of such an element on either side. So a
/// label stands midway between two node boxes, two container borders, a box and a border, whether its line runs into
/// them or past them, on the side of its line where that place is clean (`centred_place`).
pub(crate) fn gap_centred(room: &PictureRoom, own: &dyn Fn(usize) -> bool, area: Area, ambiguity: f64) -> Option<GapPlaces> {
    let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
    // Along x for a horizontal piece, along y for a vertical one.
    let span = |line: &crate::routing::labels::RoomLine, along: usize| if along == 0 { (line.x0, line.x1) } else { (line.y0, line.y1) };
    let piece = room
        .lines
        .iter()
        .enumerate()
        .filter(|&(index, line)| own(index) && {
            let (low, high) = span(line, usize::from(!line.horizontal()));
            (low..=high).contains(&centre[usize::from(!line.horizontal())])
        })
        .map(|(_, line)| (line.distance(&area) - line.half, line))
        .filter(|&(distance, _)| distance < ambiguity)
        .min_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let along = usize::from(!piece.horizontal());
    let level = if along == 0 { piece.y0 } else { piece.x0 };
    // The piece runs on where another of its own lines goes on along it — a trunk its lines share past the fork of one.
    let (mut start, mut end) = span(piece, along);
    let mut grown = true;
    while grown {
        grown = false;
        for (index, line) in room.lines.iter().enumerate() {
            let (low, high) = span(line, along);
            if own(index) && line.horizontal() == piece.horizontal() && (if along == 0 { line.y0 } else { line.x0 }) == level && low <= end && high >= start && (low < start || high > end) {
                (start, end, grown) = (start.min(low), end.max(high), true);
            }
        }
    }
    let (mut before, mut after) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut bound = |low: f64, high: f64| {
        if high <= centre[along] {
            before = before.max(high);
        } else if low >= centre[along] {
            after = after.min(low);
        }
    };
    let strip = (level.min(area[1 - along]), level.max(area[3 - along]));
    let across = |low: f64, high: f64| low <= strip.1 && high >= strip.0;
    for boxed in room.nodes.iter().chain(&room.titles).filter(|boxed| across(boxed[1 - along], boxed[3 - along])) {
        bound(boxed[along], boxed[along + 2]);
    }
    for line in room.borders.iter().filter(|line| line.horizontal() != piece.horizontal()) {
        let (low, high) = span(line, 1 - along);
        if across(low, high) {
            bound(if along == 0 { line.x0 } else { line.y0 }, if along == 0 { line.x0 } else { line.y0 });
        }
    }
    if before < start - GAP_END_TOLERANCE || after > end + GAP_END_TOLERANCE {
        return None;
    }
    let shift = (before + after) / 2.0 - centre[along];
    let mut moved = area;
    moved[along] += shift;
    moved[along + 2] += shift;
    let mut across = moved;
    (across[1 - along], across[3 - along]) = (2.0 * level - moved[3 - along], 2.0 * level - moved[1 - along]);
    Some(GapPlaces { places: [moved, across], gap: after - before, horizontal: along == 0 })
}

/// The centred places of a label in the gap its line crosses (`gap_centred`): beside its line, then the same on the
/// far side; the length of the gap along the piece; whether the piece is horizontal.
pub(crate) struct GapPlaces {
    pub places: [Area; 2],
    pub gap: f64,
    pub horizontal: bool,
}

/// The place of the label at `area` centred in the visible gap its line crosses beside it (`gap_centred`) that reads
/// clean (`LabelRoom::reads_clean`), beside its line first, then on the far side — a label that crosses its line stands
/// in no band (`inside` holds only beside it). A gap shorter than the label and the clearance at both ends has no
/// clean place for it: wherever it stands there it lies over or near a container border that bounds the gap, or near
/// a box. When `unclean` says it stands so now and no place on its own lines falls no shorter than `Shortfall::Near`, the middle is judged with the
/// borders across the piece within the clearance of it set aside: it stands midway between the two bounds, not nearer
/// one of them. Every other rule holds — a node or a title is never crossed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn centred_place(labels: &crate::routing::labels::LabelRoom, room: &PictureRoom, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, inside: &dyn Fn(usize) -> bool, area: Area, ambiguity: f64, unclean: &dyn Fn() -> bool) -> Option<Area> {
    let gap = gap_centred(room, own, area, ambiguity)?;
    let [near, far] = gap.places;
    let reads = |labels: &crate::routing::labels::LabelRoom| {
        [(near, inside), (far, &|_| false as bool)].into_iter().find(|&(place, inside)| labels.reads_clean(place, false, own, mine, inside)).map(|(place, _)| place)
    };
    if let Some(place) = reads(labels) {
        return Some(place);
    }
    let length = if gap.horizontal { area[2] - area[0] } else { area[3] - area[1] };
    if gap.gap >= length + 2.0 * labels.clearance || !unclean() {
        return None;
    }
    let bounding = |border: &crate::routing::labels::RoomLine| border.horizontal() != gap.horizontal && (border.distance(&near) < labels.clearance || border.distance(&far) < labels.clearance);
    let kept: Vec<crate::routing::labels::RoomLine> = labels.borders.iter().filter(|border| !bounding(border)).cloned().collect();
    reads(&crate::routing::labels::LabelRoom { borders: &kept, ..*labels })
}

/// The picture a label stands in, width and height, pixels: its content but the labels — the nodes, the frames and the
/// routes of the lines — and `margin` beyond, as the canvas is drawn. A label may stand beside a line that runs below
/// or past every node; it never widens the picture for another.
pub(crate) fn label_bounds(nodes: &[NodeGeometry], frames: &[FrameGeometry], edges: &[EdgeGeometry], margin: f64) -> [f64; 2] {
    let corners = nodes
        .iter()
        .map(|node| [node.x + node.width, node.y + node.height])
        .chain(frames.iter().map(|frame| [frame.x + frame.width, frame.y + frame.height]))
        .chain(edges.iter().flat_map(|edge| edge.points.iter().copied()));
    let [right, bottom] = corners.fold([0.0, 0.0], |[right, bottom]: [f64; 2], [x, y]| [right.max(x), bottom.max(y)]);
    [right + margin, bottom + margin]
}

/// With `render.band_labels_clean` (`labels.clear_first`): the label of a line that is not clean in the picture as
/// drawn — over a line, a node, a frame or a label, or as near another relation's line as its own; a band's label in
/// the body of its own band is clean — moves to the clean place nearest to it beside a straight piece of its own line
/// (`labels::LabelRoom`), when there is one; when there is none, with `render.labels_relaxed`, to the place that falls
/// least short of a clean one (`LabelRoom::best_place`): another relation's line near but farther than its own, then
/// as near as its own, then through it, every other rule kept; among equals the one the least of other lines runs
/// beside, then the nearest. It slides by `labels.picture_slide`. The
/// labels are placed on the grid; the finishing pass and the lanes move the lines after them, and a clean place may
/// appear only in the picture.
#[allow(clippy::too_many_arguments)]
/// The passes of `settle_clean_labels` that settle every label: the first, and one more for the places the labels
/// settled after a label left free.
const SETTLING_PASSES: usize = 2;

pub(crate) fn settle_clean_labels(graph: &DiagramGraph, edges: &mut [EdgeGeometry], bundles: &[Vec<usize>], nodes: &[NodeGeometry], frames: &[FrameGeometry], grid: Option<&crate::picture::GridGeometry>, halves: &[f64], shapes: &[Option<crate::looks::BandShape>], heads: &[DrawnHead], sizes: &RailSizes, settings: &RenderSettings) {
    use crate::routing::labels::{LabelRoom, Shortfall};
    let pixels = sizes.rail_pixels;
    let clearance = sizes.label_clearance * pixels;
    let [ambiguity, label_gap, step, along] = settings.label_room_rails.map(|rails| rails * pixels);
    let [width, height] = label_bounds(nodes, frames, edges, settings.canvas_margin_pixels);
    // The first pass settles every label; the second settles them again — a label settled later may have left free
    // a place an earlier one could not take while it stood there —; the passes after it only centre labels on their
    // gaps, while one moves: a label that took another wrap is judged at the middle in that wrap, and a label settled
    // later may have left the middle of another's gap free. A label moves to the middle of its gap at most once, so the
    // passes end.
    for (pass, centring) in std::iter::once(false).chain(std::iter::repeat(true)).enumerate() {
        let settling = pass < SETTLING_PASSES;
        let mut moved = false;
        for edge in 0..edges.len() {
            let Some(label) = &edges[edge].label else { continue };
            let area = label.text_box.area();
            let room = picture_room(edges, nodes, frames, grid, halves, shapes, heads);
            let others: Vec<Area> = edges.iter().enumerate().filter(|&(other, _)| other != edge).filter_map(|(_, line)| line.label.as_ref().map(|label| label.text_box.area())).collect();
            let labels = LabelRoom {
                lines: &room.lines,
                nodes: &room.nodes,
                titles: &room.titles,
                heads: &room.heads,
                borders: &room.borders,
                labels: &others,
                bounds: [0.0, 0.0, width, height],
                clearance,
                ambiguity,
                label_gap,
                margin: settings.label_overlap_margin_pixels,
                read_along: true,
                along,
            };
            let own = own_lines(graph, edges, edge, &bundles[edge], &room.lines);
            // A band's label may lie in the body of its own band.
            let inside = |index: usize| own[index] && room.lines[index].band;
            // The label's own relation: a fan's shared label stands best beside its trunk, the lines of its fan making
            // no ambiguity; a relation's own label over the piece its relation runs alone.
            let mine = |index: usize| room.lines[index].edge == edge;
            let judged = labels.judge(area, false, &|index| own[index], &mine, &inside);
            let lines: Vec<String> = label.text.lines().map(str::to_string).collect();
            let lone = settings.labels_wrap && leaves_lone_word(&lines, settings.labels_lone_word);
            // Its own lines: a fan's shared label stands beside any line of its fan.
            let pieces: Vec<usize> = (0..room.lines.len()).filter(|&index| own[index]).collect();
            let centre = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
            let wraps = match settings.labels_wrap {
                true => label_wraps(label, settings.labels_lone_word),
                false => label_wraps(label, settings.labels_lone_word).into_iter().take(1).collect(),
            };
            let params = [clearance, clearance, step];
            let found = || best_wrapped_place(&labels, &pieces, &wraps, params, &|index| own[index], &mine, Some(centre));
            // A wrap that leaves a short word alone gives way to a joined one with a clean place that falls no shorter
            // than its place and the best place found — in every pass and before the centring, so a label the clean
            // pass left in such a wrap meets it in the next. A label joins its words once, so the passes end.
            let joined = lone
                .then(|| {
                    let found = found();
                    joined_place(&labels, &pieces, &wraps, settings.labels_lone_word, params, &|index| own[index], &mine, Some(centre))
                        .filter(|(there, place, _)| joined_holds(&labels, there, *place, &judged, found.as_ref().map(|(other, _, _)| other), &|index| own[index], &mine, &inside))
                })
                .flatten();
            // A label stands centred in the visible gap its line crosses beside it where that place reads clean
            // (`LabelRoom::reads_clean`): a fan's shared label mostly beside its trunk, a relation's own label mostly
            // past the fork of a trunk it shares; in a gap too short to hold it clean, midway between its bounds when
            // no place on its own lines, in any wrap, falls no shorter than one another line passes near, its own
            // nearer (`centred_place`, `Shortfall::Near`): such a place keeps every border, the middle does not.
            let unclean = || judged.shortfall != Shortfall::Clean && found().is_none_or(|(better, _, _)| better.shortfall > Shortfall::Near);
            let centred = joined.is_none().then(|| centred_place(&labels, &room, &|index| own[index], &mine, &inside, area, ambiguity, &unclean)).flatten();
            if let Some(centred) = centred {
                let label = edges[edge].label.as_mut().expect("a label");
                let [x, y] = [round(centred[0]), round(centred[1])];
                moved |= (label.text_box.x, label.text_box.y) != (x, y);
                (label.text_box.x, label.text_box.y) = (x, y);
                continue;
            }
            if centring && joined.is_none() && !settling {
                continue;
            }
            // With `render.labels_relaxed`, a label reads as its own line's or seeks a place that does (below).
            let reads = |there: Area| labels.reads_clean(there, false, &|index| own[index], &mine, &inside);
            if judged.shortfall == Shortfall::Clean && judged.beside == 0.0 && !lone && (!settings.labels_relaxed || reads(area)) {
                continue;
            }
            // Among places that fall equally short, a label moves only for a gain of a step at least: a smaller one
            // lies within the resolution of the slide.
            let relaxed = |better: &crate::routing::labels::Judged| settings.labels_relaxed || better.shortfall == Shortfall::Clean;
            let place = joined.or_else(|| found().filter(|(better, _, _)| relaxed(better) && better.better_than(&judged, step)));
            // With `render.labels_relaxed`, a label that does not read as its own — a fan's or a bundle's off its
            // trunk, a relation's own beside a stretch it shares — takes a place on its own lines that does, in its
            // wrap or another (`reading_wrapped_place`), when the place found does not read so either: the reading is
            // the rule, the other lines beside it the order among places that keep it.
            // The best place found, where it reads so, before the first place that reads: it falls no shorter and has
            // the least of other lines beside it.
            let place = match place {
                _ if !settings.labels_relaxed => place,
                Some((_, there, _)) if reads(there) => place,
                None if reads(area) => None,
                _ => found()
                    .filter(|(_, there, _)| reads(*there))
                    .or_else(|| {
                        reading_wrapped_place(&labels, &pieces, &wraps, params, &|index| own[index], &mine, Some(centre))
                            .map(|(there, wrap)| (crate::routing::labels::Judged { shortfall: Shortfall::Clean, beside: 0.0 }, there, wrap))
                    })
                    .or(place),
            };
            if let Some((_, place, wrap)) = place {
                moved = true;
                let label = edges[edge].label.as_mut().expect("a label");
                label.text_box.x = round(place[0]);
                label.text_box.y = round(place[1]);
                if wrap > 0 {
                    let (lines, [width, height]) = &wraps[wrap];
                    label.text = lines.join("\n");
                    label.text_box.width = *width;
                    label.text_box.height = *height;
                }
            }
        }
        if centring && !moved {
            break;
        }
    }
}

/// The wraps of a label drawn, each as its lines and its size, pixels: its own first, then the other wraps of its text
/// (`text::edge_label_shapes`), the technology on its own line in each; of the other wraps, those that leave a word of
/// `lone` letters or fewer alone on a line among others last (`labels.lone_word_letters`; 0 — every wrap in its order):
/// `best_wrapped_place` takes the first that gives a clean place.
pub(crate) fn label_wraps(label: &crate::picture::EdgeLabelGeometry, lone: usize) -> Vec<(Vec<String>, [f64; 2])> {
    let own: Vec<String> = label.text.lines().map(str::to_string).collect();
    let words = own.join(" ");
    // A label keeps its technology as drawn, in its brackets (`text::edge_technology_line`): the shapes bracket it again.
    let technology = label.technology.as_deref().map(text::edge_technology_name);
    let shapes = text::edge_label_shapes(Some(&words), technology, true, label.text_box.size, text::EDGE_LABEL_MAX_LINES);
    let mut others: Vec<(Vec<String>, [f64; 2])> = shapes.into_iter().filter(|shape| shape.lines != own).map(|shape| (shape.lines, [shape.width, shape.height])).collect();
    // A stable sort: the wraps keep their order within each kind.
    others.sort_by_key(|(lines, _)| leaves_lone_word(lines, lone));
    std::iter::once((own.clone(), [label.text_box.width, label.text_box.height])).chain(others).collect()
}

/// For a label whose own wrap — the first of `wraps` (`label_wraps`) — leaves a word of `lone` letters or fewer alone on
/// a line: the clean place of the first other wrap that leaves none and has one that reads as its own
/// (`LabelRoom::reads_clean`), as `best_wrapped_place` finds it, with its index into `wraps`; with none so, the place
/// of the first such wrap that reads clean as the picture reads it (`LabelRoom::reading_place`), judged clean. None for any other label, or with no such wrap clean either way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn joined_place(labels: &crate::routing::labels::LabelRoom, pieces: &[usize], wraps: &[(Vec<String>, [f64; 2])], lone: usize, params: [f64; 3], own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, near: Option<[f64; 2]>) -> Option<(crate::routing::labels::Judged, Area, usize)> {
    if wraps.first().is_none_or(|(lines, _)| !leaves_lone_word(lines, lone)) {
        return None;
    }
    let joined: Vec<usize> = (1..wraps.len()).filter(|&wrap| !leaves_lone_word(&wraps[wrap].0, lone)).collect();
    let tried: Vec<(Vec<String>, [f64; 2])> = joined.iter().map(|&wrap| wraps[wrap].clone()).collect();
    let clean = crate::routing::labels::Judged { shortfall: crate::routing::labels::Shortfall::Clean, beside: 0.0 };
    // A clean place that does not read as the label's own is no joined place: the places that do are sought next.
    best_wrapped_place(labels, pieces, &tried, params, own, mine, near)
        .filter(|(judged, area, _)| judged.shortfall == crate::routing::labels::Shortfall::Clean && labels.reads_clean(*area, false, own, mine, &|_| false))
        .map(|(judged, area, wrap)| (judged, area, joined[wrap]))
        .or_else(|| joined.iter().find_map(|&wrap| labels.reading_place(pieces, wraps[wrap].1, params, own, mine, near).map(|area| (clean, area, wrap))))
}

/// Whether the lone-word repair takes the joined wrap's place `place`, judged `there` (`joined_place`), for a label that
/// stands judged `judged` and whose best place found is `found`: it falls no shorter than either by the rules of a
/// place — other lines running beside it farther than the ambiguity distance do not count, a short word alone on a
/// line is the worse — and it reads as the label's own (`LabelRoom::reads_clean`): a fan's or a bundle's label mostly
/// beside its trunk, a relation's own beside its own unshared part. As `genetic check` judges it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn joined_holds(labels: &crate::routing::labels::LabelRoom, there: &crate::routing::labels::Judged, place: Area, judged: &crate::routing::labels::Judged, found: Option<&crate::routing::labels::Judged>, own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, inside: &dyn Fn(usize) -> bool) -> bool {
    judged.shortfall >= there.shortfall && found.is_none_or(|other| other.shortfall >= there.shortfall) && labels.reads_clean(place, false, own, mine, inside)
}

/// Whether `lines`, more than one, hold a word of `lone` letters or fewer alone on a line: read alone, it reads as torn
/// off its words — «rebuild / at / start». The step number of the first line is drawn as a plate, not a word
/// (`text::split_step`): «2. new / version» leaves «new» alone; a plate alone on its line leaves no word.
pub(crate) fn leaves_lone_word(lines: &[String], lone: usize) -> bool {
    fn words(index: usize, line: &str) -> &str {
        if index == 0 { text::split_step(line).map_or(line, |(_, rest)| rest) } else { line }
    }
    lines.len() > 1
        && lines.iter().enumerate().map(|(index, line)| words(index, line.trim())).any(|line| !line.is_empty() && !line.contains(' ') && line.chars().count() <= lone)
}

/// The place for a label in one of its `wraps` (`label_wraps`) that reads as its own line's (`LabelRoom::reading_place`):
/// in its own wrap first, then the other wraps in their order; with the wrap, an index into `wraps`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reading_wrapped_place(labels: &crate::routing::labels::LabelRoom, pieces: &[usize], wraps: &[(Vec<String>, [f64; 2])], params: [f64; 3], own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, near: Option<[f64; 2]>) -> Option<(Area, usize)> {
    wraps.iter().enumerate().find_map(|(wrap, (_, size))| labels.reading_place(pieces, *size, params, own, mine, near).map(|there| (there, wrap)))
}

/// The place for a label in one of its `wraps` (`label_wraps`), as `LabelRoom::best_place` finds it: in its own wrap,
/// another wrap only where its own finds no clean place and the other falls less short by a slide step; with the
/// wrap, an index into `wraps`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn best_wrapped_place(labels: &crate::routing::labels::LabelRoom, pieces: &[usize], wraps: &[(Vec<String>, [f64; 2])], [clearance, inset, step]: [f64; 3], own: &dyn Fn(usize) -> bool, mine: &dyn Fn(usize) -> bool, near: Option<[f64; 2]>) -> Option<(crate::routing::labels::Judged, Area, usize)> {
    let mut best: Option<(crate::routing::labels::Judged, Area, usize)> = None;
    for (wrap, (_, size)) in wraps.iter().enumerate() {
        if best.is_some_and(|(judged, _, _)| judged.shortfall == crate::routing::labels::Shortfall::Clean) {
            break;
        }
        let found = labels.best_place(pieces, *size, [clearance, inset, step], own, mine, near);
        if let Some((judged, area)) = found
            && best.is_none_or(|(least, _, _)| judged.better_than(&least, step))
        {
            best = Some((judged, area, wrap));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::geometry::tests::labelled;

    /// The label a bundle keeps stands for the relations that show none, and for what their labels stood for — a
    /// fan's shared label among them —; the others show none.
    #[test]
    fn a_bundle_label_stands_for_its_other_relations() {
        let edge = |id: &str, label: Option<serde_json::Value>| -> EdgeGeometry {
            serde_json::from_value(serde_json::json!({
                "id": id, "from": id, "to": "hub", "variant": "default", "points": [[0, 0], [10, 0]], "label": label
            }))
            .unwrap()
        };
        let text = |stands_for: &[&str]| {
            Some(serde_json::json!({ "text": "raw events", "stands_for": stands_for, "x": 0, "y": 0, "width": 40, "height": 12, "size": 9 }))
        };
        let mut edges = vec![edge("a", text(&[])), edge("b", text(&["x", "a"])), edge("c", None), edge("d", text(&["y"]))];
        drop_bundled_labels(&mut edges, &[vec![0, 1, 2]]);
        assert_eq!(edges[0].label.as_ref().unwrap().stands_for, ["b", "x", "c"]);
        assert!(edges[1].label.is_none() && edges[2].label.is_none());
        assert_eq!(edges[3].label.as_ref().unwrap().stands_for, ["y"], "a relation of no bundle keeps its label as it was");
    }

    /// A wrap that leaves a word of three letters or fewer alone on a line among others: «rebuild / at / start», not
    /// «rebuild / at start», nor one line, nor any with 0.
    #[test]
    fn a_wrap_leaves_a_lone_short_word() {
        let lines = |text: &[&str]| text.iter().map(|line| line.to_string()).collect::<Vec<_>>();
        assert!(leaves_lone_word(&lines(&["rebuild", "at", "start"]), 3));
        assert!(!leaves_lone_word(&lines(&["rebuild", "at start"]), 3));
        assert!(!leaves_lone_word(&lines(&["at"]), 3));
        assert!(!leaves_lone_word(&lines(&["rebuild", "at", "start"]), 0));
    }

    /// The label of a band stands inside its body before the head when its text fits there; a label across the
    /// outline moves inside.
    #[test]
    fn a_band_label_stands_inside_the_body_before_the_head() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"types":{"flow":{"legend":"Flow","band":14}},"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}],
               "relations":[{"from":"a","to":"b","type":"flow","label":"loaves"}]}"#,
        );
        let mut settings = crate::settings::Settings::for_tests().render;
        settings.node_types = crate::looks::merged_types(&settings.node_types, &spec, std::path::Path::new(".")).unwrap();
        // Across the lower outline and the back of the head.
        let mut edges = vec![labelled("r0", vec![[0.0, 50.0], [100.0, 50.0]], [60.0, 53.0, 39.0, 14.0])];
        settle_band_labels(&mut edges, &[], &[], &[], &spec, &settings, 4.5);
        let text = &edges[0].label.as_ref().unwrap().text_box;
        let band = crate::looks::LineLook::of("flow", &settings.node_types["flow"]).unwrap().band.unwrap();
        let back = 100.0 - crate::looks::band_head_back(&band);
        assert_eq!(text.y + text.height / 2.0, 50.0);
        assert!(text.x + text.width - text::EDGE_LABEL_SIDE_PAD <= back - 4.5 + 0.01, "{text:?} {back}");
        assert!(text.x + text::EDGE_LABEL_SIDE_PAD >= 4.5 - 0.01);
    }

    /// A label beside its band that lies across another band of its look — the trunk of their fan — leaves it for
    /// the nearest free room that lies over nothing, and stands in its middle: on its side of its own band, between
    /// the start of its band and the band coming down, its text the clearance off that band at the most.
    #[test]
    fn a_band_label_leaves_a_band_of_its_own_look() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"types":{"flow":{"legend":"Flow","band":6}},"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"from":"a","to":"b","type":"flow","label":"loaves"},{"from":"c","to":"b","type":"flow"}]}"#,
        );
        let mut settings = crate::settings::Settings::for_tests().render;
        settings.node_types = crate::looks::merged_types(&settings.node_types, &spec, std::path::Path::new(".")).unwrap();
        // `r0` along y = 50; `r1` comes down x = 60 onto it and runs on with it. The label of `r0` stands above its
        // band, across the piece of `r1` that comes down.
        let trunk: EdgeGeometry = serde_json::from_value(serde_json::json!({
            "id": "r1", "from": "c", "to": "b", "variant": "default", "points": [[60.0, 0.0], [60.0, 50.0], [100.0, 50.0]]
        }))
        .unwrap();
        let mut edges = vec![labelled("r0", vec![[0.0, 50.0], [100.0, 50.0]], [40.0, 30.0, 40.0, 14.0]), trunk];
        settle_band_labels(&mut edges, &[], &[], &[], &spec, &settings, 4.5);
        let text = edges[0].label.as_ref().unwrap().text_box.area();
        let band = crate::looks::LineLook::of("flow", &settings.node_types["flow"]).unwrap().band.unwrap();
        let down = piece_area([60.0, 0.0], [60.0, 50.0], band.half_extent());
        assert!(!meets(&grown(text, 4.5), &down, 0.0), "{text:?} meets the band coming down {down:?}");
        assert!(text[3] <= 50.0 - band.half_extent() - 4.5 + 0.01, "{text:?}: above its band");
        // The middle of the label anywhere from the start of its band to where its text keeps the clearance off the
        // band coming down: the middle of that room.
        let words = (text[2] - text[0]) - 2.0 * text::EDGE_LABEL_SIDE_PAD;
        let room = [0.0, down[0] - 4.5 - words / 2.0];
        assert!(((text[0] + text[2]) / 2.0 - (room[0] + room[1]) / 2.0).abs() < 0.01, "{text:?} {room:?}");
        assert!(!overlaps(grown(text, settings.label_overlap_margin_pixels), crate::looks::line_rect([60.0, 0.0], [60.0, 50.0])));
    }
}
