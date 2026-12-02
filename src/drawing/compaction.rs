//! Compaction of the found layout around the already routed relations. This is not a search: composition, routes and
//! labels stay, only redundant rails and paddings go.
//!
//! 1. Frame padding: the tightest variant where no frame border runs along a route segment,
//!    lies on a bend or crosses a frame title.
//! 2. Rail compaction: rails holding nothing needed are removed — no cross route segment,
//!    node, straight port piece, label, frame band or room between a frame and its nodes. An inner
//!    segment stays at least min_run long, the gap between nodes at least min_gap. Between two bands of the grid
//!    the corridor keeps the two paddings and the room of what stands before the shared border, no more.

use crate::routing::evaluation::Evaluation;
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::flows::Extent;
use crate::pixels::Rect;
use crate::slots::{
    Axis, BandFrame, FrameRect, Port, empty_band_room, frame_around, grid_outline, join_bound_frames, side_axis,
    side_step, table_outline, table_strips,
};
use crate::routing::labels::PlacedLabel;
use crate::looks::BandRails;
use crate::routing::router::Route;
use crate::settings::CompactionSettings;
use crate::sizes::RailSizes;
use std::collections::BTreeSet;

/// The share of the label clearance a border of the grid keeps from a label: as the placement of labels keeps it.
const LABEL_BORDER_SHARE: f64 = crate::routing::labels::BORDER_SHARE;

/// Layout after compaction, in fractional rails.
pub struct CompactedLayout {
    pub node_boxes: Vec<Rect>,
    /// The slots each node spans, compacted: its box down to the bottom of its last slot. A tall box may end above
    /// it; the room between holds no other node.
    pub node_spans: Vec<Rect>,
    /// Route bends of each relation.
    pub route_points: Vec<Vec<(f64, f64)>>,
    pub labels: Vec<PlacedLabel>,
    pub frames: Vec<FrameRect>,
    /// The empty bands of the grid as frames of their titles.
    pub bands: Vec<BandFrame>,
    /// The ports of every side of every node, by node and side as the slots number them, compacted: none for a side
    /// with its middle port alone and for the left and right side of a tall node, whose ports stand by its rows.
    pub side_ports: Vec<[Option<SidePorts>; 4]>,
    /// By relation, at its source and at its target: the place of its lane as the routing laid it, pixels
    /// (`Router::lane_places`); empty — the picture lays the lanes.
    pub lanes: Vec<[Option<f64>; 2]>,
}

/// Where the ports of a side stand, along the side: its middle port, the distance between neighbouring ports and the
/// farthest port from the middle; in fractional rails, or in pixels once drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidePorts {
    pub middle: f64,
    pub spacing: f64,
    pub reach: f64,
}

impl SidePorts {
    /// The ports of every side of every node of `slots`, along each side mapped by `map` of its axis; `span_of` — the
    /// rows a node covers.
    fn of_slots(slots: &crate::slots::SlotLayout, span_of: impl Fn(usize) -> i32, map: impl Fn(Axis, f64) -> f64) -> Vec<[Option<SidePorts>; 4]> {
        slots
            .ports_by_node
            .iter()
            .enumerate()
            .map(|(node, by_side)| {
                std::array::from_fn(|side| {
                    // The left and the right side of a tall node have a port by each row it covers.
                    let along_axis = side_axis(side).other();
                    if along_axis == Axis::Down && span_of(node) > 1 {
                        return None;
                    }
                    let along = |port: &Port| map(along_axis, along_axis.pick(port.x, port.y) as f64);
                    let ports: Vec<&Port> = by_side[side].iter().map(|&id| &slots.ports[id]).collect();
                    let middle = along(ports.iter().find(|port| !port.extra)?);
                    let offsets = ports.iter().filter(|port| port.extra).map(|port| (along(port) - middle).abs());
                    let spacing = offsets.clone().fold(f64::INFINITY, f64::min);
                    let reach = offsets.fold(0.0, f64::max);
                    spacing.is_finite().then_some(SidePorts { middle, spacing, reach })
                })
            })
            .collect()
    }
}

/// The frames of one padding variant: as drawn — the bands of the grid joined —, each with its own padding alone,
/// and the empty bands of the grid.
struct Framing {
    joined: Vec<FrameRect>,
    own: Vec<FrameRect>,
    bands: Vec<BandFrame>,
    /// The title strips of a table: the axis across them, and their low and high side on it.
    strips: Vec<(Axis, f64, f64)>,
}

impl Framing {
    /// The frames as drawn, the empty bands among them.
    fn drawn(&self) -> Vec<FrameRect> {
        self.joined.iter().copied().chain(self.bands.iter().map(|band| band.frame)).collect()
    }

    /// The frames of the grid as drawn: its cells and its empty bands. A shared border has no gap beside it, so a
    /// tighter padding that moves it moves it onto what stood next to it.
    fn of_grid(&self, graph: &DiagramGraph) -> Vec<FrameRect> {
        let cells = self.joined.iter().filter(|frame| graph.containers[frame.container].area.is_some()).copied();
        cells.chain(self.bands.iter().map(|band| band.frame)).collect()
    }
}

/// A corridor between two neighbouring bands of the grid in the slot layout, along one axis: the cells of the two
/// bands share one border in it, and the later band keeps its padding exactly up to that border. Compaction keeps no
/// line for the paddings on its two sides; it keeps the room they need and the room of what stands before the border.
struct SharedCorridor {
    axis: Axis,
    /// Where the content of the earlier band ends and where that of the later band begins, rails.
    content_end: f64,
    content_start: f64,
    /// From the shared border to the content of the later band: its padding and the empty bands between, rails.
    after_border: f64,
    /// The least room between the two contents: the padding of the earlier band too, rails.
    least: f64,
}

/// The corridors between the bands of the grid and what compaction keeps no line for in them: the sides of the
/// cells that face such a corridor, by container, axis and side — the low and the high one —, and the empty bands
/// standing between two bands.
struct SharedSides {
    corridors: Vec<SharedCorridor>,
    open: Vec<[[bool; 2]; 2]>,
    inner_empty: Vec<usize>,
}

impl SharedSides {
    /// Read on the frames with their own paddings in the slot layout. `room` — the room of an empty band, rails.
    fn of(graph: &DiagramGraph, own: &[FrameRect], room: f64, sizes: &RailSizes) -> SharedSides {
        let mut shared = SharedSides { corridors: Vec::new(), open: vec![[[false; 2]; 2]; own.len()], inner_empty: Vec::new() };
        for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == Extent::Full) {
            let axis = binding.axis;
            let inner = |frame: &FrameRect| frame.inner.span(axis);
            let outer = |frame: &FrameRect| frame.span(axis);
            // A line with no cell on one side has no border two cells share.
            for (position, earlier, later) in binding.lines().filter(|(_, before, after)| !before.is_empty() && !after.is_empty()) {
                let content_end = earlier.iter().map(|&cell| inner(&own[cell]).1).fold(f64::NEG_INFINITY, f64::max);
                let content_start = later.iter().map(|&cell| inner(&own[cell]).0).fold(f64::INFINITY, f64::min);
                let padding_end = earlier.iter().map(|&cell| outer(&own[cell]).1 - inner(&own[cell]).1).fold(0.0, f64::max);
                let padding_start = later.iter().map(|&cell| inner(&own[cell]).0 - outer(&own[cell]).0).fold(0.0, f64::max);
                let empties: Vec<usize> = (0..graph.grid_empty_bands.len())
                    .filter(|&index| graph.grid_empty_bands[index].axis == binding.axis && graph.grid_empty_bands[index].before == position)
                    .collect();
                let rooms: f64 = empties.iter().map(|&index| empty_band_room(graph, index, room, sizes)).sum();
                shared.inner_empty.extend(empties);
                shared.corridors.push(SharedCorridor {
                    axis,
                    content_end,
                    content_start,
                    after_border: padding_start + rooms,
                    least: padding_end + padding_start + rooms,
                });
                for &cell in &earlier {
                    shared.open[cell][axis as usize][1] = true;
                }
                for &cell in &later {
                    shared.open[cell][axis as usize][0] = true;
                }
            }
        }
        shared
    }
}

/// Whether no border of the frames runs through a relation label, with the clearance.
fn labels_clear(frames: &[FrameRect], labels: &[PlacedLabel], clearance: f64) -> bool {
    frames.iter().all(|frame| sides(frame).iter().all(|&(horizontal, line, from, to)| side_clear_of_labels(horizontal, line, from, to, labels, clearance)))
}

/// The sides of a frame: horizontal or not, line, from and to.
fn sides(frame: &FrameRect) -> [(bool, f64, f64, f64); 4] {
    [
        (true, frame.y0, frame.x0, frame.x1),
        (true, frame.y1, frame.x0, frame.x1),
        (false, frame.x0, frame.y0, frame.y1),
        (false, frame.x1, frame.y0, frame.y1),
    ]
}

/// Whether a side of a frame — horizontal or not, its line, from and to — runs through no relation label, with the
/// clearance.
fn side_clear_of_labels(horizontal: bool, line: f64, from: f64, to: f64, labels: &[PlacedLabel], clearance: f64) -> bool {
    labels.iter().all(|label| side_clear_of(horizontal, line, from, to, &label.label_box, clearance))
}

/// Whether a side of a frame — horizontal or not, its line, from and to — runs through no part of a box widened by the
/// clearance.
fn side_clear_of(horizontal: bool, line: f64, from: f64, to: f64, b: &Rect, clearance: f64) -> bool {
    let ((low, high), (across_low, across_high)) = if horizontal { ((b.x0, b.x1), (b.y0, b.y1)) } else { ((b.y0, b.y1), (b.x0, b.x1)) };
    let along = high + clearance > from && low - clearance < to;
    !(along && across_low - clearance < line && line < across_high + clearance)
}

/// Route piece under a label: end coordinates along the piece and the piece line.
#[derive(Debug, Clone, Copy)]
struct LabelRun {
    /// The axis the piece runs along.
    axis: Axis,
    start: f64,
    end: f64,
    line: f64,
    /// Room the heads of the relation keep at the start and at the end of the piece, rails.
    room: [f64; 2],
}

/// Room the heads of a relation take along its line at its start and its end, rails: the arrowhead at the end for a
/// relation of the look of every relation.
fn head_room(graph: &DiagramGraph, edge: usize, settings: &CompactionSettings) -> [f64; 2] {
    graph.head_rails.get(edge).copied().unwrap_or([0.0, settings.arrow_rails])
}

fn integer_range(from: f64, to: f64) -> std::ops::RangeInclusive<i64> {
    (from.floor() as i64)..=(to.ceil() as i64)
}

/// Frames from container slot rectangles and paddings of variant pad_step_pixels. The rectangle is the bound one
/// (`flows::bound_rects`), so a frame may enclose empty slots. Slot coordinates are the column and row
/// starts of the slot layout; `map` converts them to compacted ones along an axis. The bands of the grid are joined
/// after the mapping: a shared border stays shared, and an empty band keeps its room.
fn frames_for(
    graph: &DiagramGraph,
    genes: &Genes,
    slots: &crate::slots::SlotLayout,
    map: &dyn Fn(Axis, f64) -> f64,
    sizes: &RailSizes,
    pad_step_pixels: f64,
) -> Framing {
    let rects = crate::flows::all_bound_rects(graph, genes);
    let offsets = sizes.frame_offsets(graph, &rects, Some(pad_step_pixels));
    let own: Vec<FrameRect> = rects
        .iter()
        .enumerate()
        .map(|(index, rect)| {
            let inner = Rect {
                x0: map(Axis::Right, slots.column_starts[rect.first_column as usize] as f64),
                y0: map(Axis::Down, slots.row_starts[rect.first_row as usize] as f64),
                x1: map(Axis::Right, (slots.column_starts[rect.last_column as usize] + sizes.node_width) as f64),
                y1: map(Axis::Down, (slots.row_starts[rect.last_row as usize] + sizes.node_height) as f64),
            };
            frame_around(index, inner, &offsets[index])
        })
        .collect();
    let mut joined = own.clone();
    let bands = join_bound_frames(graph, &mut joined, slots.empty_band_room, sizes);
    let strips = match (&sizes.table, grid_outline(graph, &joined, &bands)) {
        (Some(_), Some(cells)) => table_strips(cells, table_outline(cells, sizes)),
        _ => Vec::new(),
    };
    Framing { joined, own, bands, strips }
}

/// Whether a frame variant fits: borders do not run along routes or lie on bends, routes do not touch titles — a route
/// whose lanes carry its line off its routed line keeps the titles off by that much more (`lanes`, rails by route).
fn frames_fit(
    frames: &[FrameRect],
    routes: &[&Route],
    lanes: &[f64],
    clearance: f64,
    title_clearance: f64,
) -> bool {
    let routes: Vec<Vec<(f64, f64)>> =
        routes.iter().map(|route| route.points.iter().map(|&(x, y)| (x as f64, y as f64)).collect()).collect();
    frames.iter().all(|frame| {
        routes.iter().zip(lanes).all(|(points, &lane)| {
            sides(frame).iter().all(|&(horizontal, line, from, to)| side_fits(horizontal, line, from, to, points, clearance))
                && title_fits(&frame.title, points, title_clearance + lane)
        })
    })
}

/// Whether a side of a frame — horizontal or not, its line, from and to — runs along no segment of a route and lies
/// on no bend of it, with the clearance.
fn side_fits(horizontal: bool, line: f64, from: f64, to: f64, points: &[(f64, f64)], clearance: f64) -> bool {
    let along = points.windows(2).all(|pair| {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        if (ay == by) != horizontal {
            return true;
        }
        let (position, low, high) = if horizontal { (ay, ax.min(bx), ax.max(bx)) } else { (ax, ay.min(by), ay.max(by)) };
        !((position - line).abs() < clearance && high > from && low < to)
    });
    along
        && points.iter().skip(1).take(points.len().saturating_sub(2)).all(|&(x, y)| {
            let (distance, along) = if horizontal { ((y - line).abs(), x) } else { ((x - line).abs(), y) };
            !(distance < clearance && along > from - clearance && along < to + clearance)
        })
}

/// Whether a route keeps off a frame title, with the clearance. A cell of a table has no title.
fn title_fits(title: &crate::slots::TitleBox, points: &[(f64, f64)], clearance: f64) -> bool {
    title.width <= 0.0
        || points.windows(2).all(|pair| {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            !(ax.max(bx) >= title.x0 - clearance
                && ax.min(bx) <= title.x0 + title.width + clearance
                && ay.max(by) >= title.y0 - clearance
                && ay.min(by) <= title.y0 + title.height + clearance)
        })
}

/// The step of the places tried for a shared border of the grid, rails.
const BORDER_STEP_RAILS: f64 = 0.25;

/// The slack of a corridor between two bands of the grid — the room beyond the paddings of both, which the earlier
/// band takes — split between them: the shared border moves to the middle of the slack, or to the place nearest to it
/// where it runs along no line, lies on no bend and through no label, and the title of the later band, which moves with
/// the border, keeps off every line. A corridor with an empty band in it keeps its border, and so does a border over
/// the title of an area. `own` — the frames with
/// their own paddings; `frames` — as drawn, changed in place; `routes` and `labels` — compacted.
fn centre_shared_borders(
    graph: &DiagramGraph,
    own: &[FrameRect],
    frames: &mut [FrameRect],
    routes: &[Vec<(f64, f64)>],
    labels: &[PlacedLabel],
    sizes: &RailSizes,
) {
    for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == Extent::Full) {
        let axis = binding.axis;
        let along_x = axis == Axis::Right;
        // A line with no cell on one side has no border two cells share.
        for (position, earlier, later) in binding.lines().filter(|(_, before, after)| !before.is_empty() && !after.is_empty()) {
            let between = graph.grid_empty_bands.iter().any(|empty| empty.axis == binding.axis && empty.before == position);
            // A border over the title of an area keeps its place: moved up, it would part the title from what the
            // area holds. The band before takes the slack.
            let titled = |cell: &usize| {
                let table = sizes.table.as_ref();
                graph.containers[*cell].area.is_some_and(|area| table.is_some_and(|table| table.area(area).is_some()))
            };
            if !along_x && later.iter().any(titled) {
                continue;
            }
            let slack_start = earlier.iter().map(|&cell| own[cell].span(axis).1).fold(f64::NEG_INFINITY, f64::max);
            let border = later.iter().map(|&cell| frames[cell].span(axis).0).fold(f64::INFINITY, f64::min);
            if between || border - slack_start < BORDER_STEP_RAILS {
                continue;
            }
            // The border runs across the axis over the whole binding.
            let cells = || binding.members.iter().map(|member| &frames[member.container]);
            let from = cells().map(|frame| frame.span(axis.other()).0).fold(f64::INFINITY, f64::min);
            let to = cells().map(|frame| frame.span(axis.other()).1).fold(f64::NEG_INFINITY, f64::max);
            let middle = (slack_start + border) / 2.0;
            let mut places: Vec<f64> = (0..)
                .map(|step| border - step as f64 * BORDER_STEP_RAILS)
                .take_while(|&place| place >= slack_start)
                .collect();
            places.sort_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs()));
            let fits = |place: f64| {
                let titles_clear = later.iter().all(|&cell| {
                    let mut title = frames[cell].title;
                    match along_x {
                        true => title.x0 += place - border,
                        false => title.y0 += place - border,
                    }
                    routes.iter().all(|points| title_fits(&title, points, sizes.label_clearance))
                });
                titles_clear
                    && routes.iter().all(|points| side_fits(!along_x, place, from, to, points, sizes.frame_clearance))
                    && side_clear_of_labels(!along_x, place, from, to, labels, sizes.label_clearance * LABEL_BORDER_SHARE)
            };
            let Some(place) = places.into_iter().find(|&place| fits(place)) else { continue };
            for &cell in &earlier {
                match along_x {
                    true => frames[cell].x1 = place,
                    false => frames[cell].y1 = place,
                }
            }
            for &cell in &later {
                let frame = &mut frames[cell];
                match along_x {
                    true => {
                        frame.title.x0 += place - frame.x0;
                        frame.x0 = place;
                    }
                    false => {
                        frame.title.y0 += place - frame.y0;
                        frame.y0 = place;
                    }
                }
            }
        }
    }
}

/// Route piece under a label: horizontal — the label is above or below it, vertical — beside it. `band` — the half of
/// the band about its line, in rails, when the relation is a band: its label
/// stands that much farther off the line, or inside the band, centred on a horizontal line.
fn label_run(label: &PlacedLabel, route: &Route, clearance: f64, band: Option<f64>) -> Option<LabelRun> {
    let label_box = label.label_box;
    let clearance = clearance + band.unwrap_or(0.0);
    for pair in route.points.windows(2) {
        let ((ax, ay), (bx, by)) = (
            (pair[0].0 as f64, pair[0].1 as f64),
            (pair[1].0 as f64, pair[1].1 as f64),
        );
        if label.along_horizontal && ay == by {
            let inside = band.is_some() && ((label_box.y0 + label_box.y1) / 2.0 - ay).abs() < SAME_LINE;
            let on_line = (label_box.y1 + clearance - ay).abs() < SAME_LINE
                || (label_box.y0 - clearance - ay).abs() < SAME_LINE
                || inside;
            let center = (label_box.x0 + label_box.x1) / 2.0;
            if on_line && center >= ax.min(bx) - SAME_LINE && center <= ax.max(bx) + SAME_LINE {
                return Some(LabelRun {
                    axis: Axis::Right,
                    start: ax,
                    end: bx,
                    line: ay,
                    room: [0.0, 0.0],
                });
            }
        }
        if !label.along_horizontal && ax == bx {
            let on_line = (label_box.x1 + clearance - ax).abs() < SAME_LINE
                || (label_box.x0 - clearance - ax).abs() < SAME_LINE;
            let center = (label_box.y0 + label_box.y1) / 2.0;
            if on_line && center >= ay.min(by) - SAME_LINE && center <= ay.max(by) + SAME_LINE {
                return Some(LabelRun {
                    axis: Axis::Down,
                    start: ay,
                    end: by,
                    line: ax,
                    room: [0.0, 0.0],
                });
            }
        }
    }
    None
}

/// Part of the piece under a label between cross route segments: the label stays where assignment
/// put it and does not run onto a fan spine or a foreign line. `beside_band` — the label of a band, beside it: a
/// segment that only leaves the line to the side away from the label does not bound it.
fn clip_by_crossing_routes(
    run: LabelRun,
    label: &PlacedLabel,
    routes: &[&Route],
    clearance: f64,
    beside_band: bool,
) -> LabelRun {
    let label_box = label.label_box;
    let (low, high) = label_box.span(run.axis);
    let center = (low + high) / 2.0;
    // The side of the line the label stands on, across the piece: −1 before it, 1 after it, 0 on it.
    let (near, far) = label_box.span(run.axis.other());
    let label_side = if !beside_band {
        0
    } else if far <= run.line {
        -1
    } else if near >= run.line {
        1
    } else {
        0
    };
    let (mut low, mut high) = (run.start.min(run.end), run.start.max(run.end));
    for route in routes {
        for pair in route.points.windows(2) {
            let ((ax, ay), (bx, by)) = (
                (pair[0].0 as f64, pair[0].1 as f64),
                (pair[1].0 as f64, pair[1].1 as f64),
            );
            if !run.axis.pick(ax == bx, ay == by) {
                continue;
            }
            let at = run.axis.pick(ax, ay);
            let (from, to) = run.axis.pick((ay.min(by), ay.max(by)), (ax.min(bx), ax.max(bx)));
            if run.line < from || run.line > to || at <= low || at >= high {
                continue;
            }
            if (label_side < 0 && from >= run.line) || (label_side > 0 && to <= run.line) {
                continue;
            }
            if at < center {
                low = low.max(at + clearance);
            } else {
                high = high.min(at - clearance);
            }
        }
    }
    if run.end >= run.start {
        LabelRun {
            start: low,
            end: high,
            ..run
        }
    } else {
        LabelRun {
            start: high,
            end: low,
            ..run
        }
    }
}

/// Part of the piece under a label that its relation has alone: a route of another relation on the run's line — a
/// trunk they share — bounds it by `clearance` past its end on the side of the label's middle, or on the side with more
/// room when the middle lies on it. `own` — the relations whose routes are the label's: its relation's, and its fan's
/// for a fan's shared label, which owns the trunk of its fan.
fn clip_by_shared_routes(run: LabelRun, label: &PlacedLabel, routes: &[&Route], clearance: f64, own: &dyn Fn(usize) -> bool) -> LabelRun {
    let (low, high) = label.label_box.span(run.axis);
    let center = (low + high) / 2.0;
    let (mut low, mut high) = (run.start.min(run.end), run.start.max(run.end));
    for route in routes.iter().filter(|route| !own(route.edge)) {
        for pair in route.points.windows(2) {
            let ((ax, ay), (bx, by)) = ((pair[0].0 as f64, pair[0].1 as f64), (pair[1].0 as f64, pair[1].1 as f64));
            if !run.axis.pick(ay == by, ax == bx) || run.axis.pick(ay, ax) != run.line {
                continue;
            }
            let (from, to) = run.axis.pick((ax.min(bx), ax.max(bx)), (ay.min(by), ay.max(by)));
            if to <= low || from >= high {
                continue;
            }
            if to <= center || (from < center && high - to >= from - low) {
                low = low.max(to + clearance);
            } else {
                high = high.min(from - clearance);
            }
        }
    }
    let [start, end] = if run.end >= run.start { [low, high] } else { [high, low] };
    LabelRun { start, end, ..run }
}

/// Required lines of an axis: x — vertical rails, y — horizontal ones.
#[allow(clippy::too_many_arguments)]
fn essential_lines(
    axis: Axis,
    node_boxes: &[Rect],
    routes: &[&Route],
    band_rails: &[Option<BandRails>],
    ports: &[Port],
    labels: &[(PlacedLabel, Option<LabelRun>)],
    frames: &[FrameRect],
    bands: &[BandFrame],
    strips: &[(Axis, f64, f64)],
    shared: &SharedSides,
    sizes: &RailSizes,
    limit: i64,
    lane_room: &[(bool, (i32, i32))],
) -> BTreeSet<i64> {
    let mut keep = BTreeSet::new();
    // The room of the lanes the routing laid keeps its rails beside the pieces: no line comes into it.
    for &(horizontal, (x, y)) in lane_room {
        if axis.pick(!horizontal, horizontal) {
            keep.insert(axis.pick(x, y) as i64);
        }
    }
    for node_box in node_boxes {
        let (low, high) = node_box.span(axis);
        keep.extend(integer_range(low, high));
    }
    for route in routes {
        for pair in route.points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            // A segment across the axis keeps its line; bends keep theirs.
            if axis.pick(ax == bx, ay == by) {
                keep.insert(axis.pick(ax, ay) as i64);
            }
        }
        for &(x, y) in &route.points {
            keep.insert(axis.pick(x, y) as i64);
        }
        // A band keeps the rails of its reach beside every piece and every bend: no line comes nearer.
        if let Some(band) = band_rails.get(route.edge).copied().flatten() {
            for &(x, y) in &route.points {
                let line = axis.pick(x, y) as i64;
                keep.extend(line - band.reach as i64..=line + band.reach as i64);
            }
        }
        // Straight port pieces keep all their lines.
        for port in [&ports[route.source_port], &ports[route.target_port]] {
            if side_axis(port.side) != axis {
                continue;
            }
            let start = axis.pick(port.x, port.y) as i64;
            let sign = side_step(port.side) as i64;
            for step in 0..=sizes.port_straight as i64 {
                keep.insert(start + sign * step);
            }
        }
    }
    // A label along its piece keeps no lines — it needs the piece length and is centred on it after
    // compaction. Across the piece a label keeps its lines.
    let clearance = sizes.label_clearance;
    for (label, run) in labels {
        if run.is_some_and(|run| run.axis == axis) {
            continue;
        }
        let (from, to) = label.label_box.span(axis);
        keep.extend(integer_range(from - clearance, to + clearance));
    }
    let frame_clearance = sizes.frame_clearance;
    for (container, frame) in frames.iter().enumerate() {
        let [low_open, high_open] = shared.open[container][axis as usize];
        let ((outer_low, outer_high), (inner_low, inner_high)) = (frame.span(axis), frame.inner.span(axis));
        // A side facing a shared border keeps the room of the corridor instead (`compact_axis`).
        if !low_open {
            keep.extend(integer_range(outer_low - frame_clearance, inner_low));
        }
        if !high_open {
            keep.extend(integer_range(inner_high, outer_high + frame_clearance));
        }
        // The title stands at its inset from the low side: past a shared border it lies in the corridor's room.
        if !low_open {
            let (title_low, title_high) = frame.title.span(axis);
            keep.extend(integer_range(title_low - clearance, title_high + clearance));
        }
    }
    // An empty band of the grid keeps its whole room, its borders with their clearance and its title; one between
    // two bands has its room in the corridor's.
    for band in bands {
        let (low, high) = band.frame.span(axis);
        let inner = band.axis == axis && shared.inner_empty.contains(&band.empty);
        if band.axis == axis && !inner {
            keep.extend(integer_range(low - frame_clearance, high + frame_clearance));
        }
        if !inner {
            let (title_low, title_high) = band.frame.title.span(axis);
            keep.extend(integer_range(title_low - clearance, title_high + clearance));
        }
    }
    // A title strip of a table keeps its whole room, with the clearance of a frame band beyond the outer border.
    for &(_, low, high) in strips.iter().filter(|strip| strip.0 == axis) {
        keep.extend(integer_range(low - frame_clearance, high));
    }
    keep.into_iter()
        .filter(|&line| line >= 0 && line < limit)
        .collect()
}

/// Maps an old axis coordinate to a new one: the integer part via the table, the fraction is kept.
struct AxisMapping {
    new_position: Vec<i64>,
}

impl AxisMapping {
    fn map(&self, value: f64) -> f64 {
        let whole = value.floor();
        let index = (whole.max(0.0) as usize).min(self.new_position.len() - 1);
        self.new_position[index] as f64 + (value - whole)
    }
}

/// Compacts one axis.
#[allow(clippy::too_many_arguments)]
fn compact_axis(
    axis: Axis,
    layout_size: usize,
    node_boxes: &[Rect],
    routes: &[&Route],
    bands: &[Option<BandRails>],
    ports: &[Port],
    labels: &[(PlacedLabel, Option<LabelRun>)],
    frames: &[FrameRect],
    empty_bands: &[BandFrame],
    strips: &[(Axis, f64, f64)],
    shared: &SharedSides,
    sizes: &RailSizes,
    settings: &CompactionSettings,
    lane_room: &[(bool, (i32, i32))],
    end_rails: &[[i32; 2]],
) -> AxisMapping {
    let limit = layout_size as i64;
    let mut keep = essential_lines(
        axis, node_boxes, routes, bands, ports, labels, frames, empty_bands, strips, shared, sizes, limit, lane_room,
    );
    // Margin before the first required line: at most margin.
    let first = *keep.iter().next().unwrap_or(&0);
    for line in (first - sizes.margin as i64).max(0)..first {
        keep.insert(line);
    }
    // At least count required lines must remain between a and b.
    let need = |keep: &mut BTreeSet<i64>, a: f64, b: f64, count: usize| {
        let (low, high) = (a.min(b) as i64, a.max(b) as i64);
        let mut have = keep.range(low + 1..=high).count();
        let mut line = low + 1;
        while line <= high && have < count {
            if keep.insert(line) {
                have += 1;
            }
            line += 1;
        }
    };
    for _ in 0..20 {
        let before = keep.len();
        // Segments along the axis obey the rules: end ones are straight port pieces, inner ones min_run.
        for route in routes {
            let points = &route.points;
            for index in 0..points.len() - 1 {
                let ((ax, ay), (bx, by)) = (points[index], points[index + 1]);
                if !axis.pick(ay == by, ax == bx) {
                    continue;
                }
                let at_end = index == 0 || index == points.len() - 2;
                let (a, b) = (axis.pick(ax, ay), axis.pick(bx, by));
                let shortest = if at_end {
                    let least = end_rails.get(route.edge).map_or(0, |rails| rails[usize::from(index != 0)]);
                    sizes.port_straight.max(least)
                } else {
                    sizes.min_run
                };
                // The last piece of a band holds its whole head.
                let head = bands.get(route.edge).copied().flatten().map_or(0, |band| band.head);
                let shortest = if index == points.len() - 2 { shortest.max(head) } else { shortest };
                need(&mut keep, a as f64, b as f64, shortest as usize);
            }
        }
        // A piece under a label holds the label with margins and room for the heads.
        for (label, run) in labels {
            let Some(run) = run.filter(|run| run.axis == axis) else {
                continue;
            };
            let (low, high) = label.label_box.span(axis);
            let length = high - low + 2.0 * settings.label_inset_rails + run.room[1] + run.room[0];
            need(&mut keep, run.start, run.end, length.ceil() as usize);
        }
        // Neighbouring nodes on the axis: no closer than min_gap lines. A pair whose spans across the axis come within
        // min_gap of each other — diagonal neighbours among them — keeps it too, so their corners never meet nearer.
        let gap = f64::from(settings.min_gap_rails);
        let mut sorted: Vec<&Rect> = node_boxes.iter().collect();
        sorted.sort_by(|a, b| a.span(axis).0.total_cmp(&b.span(axis).0));
        for first_index in 0..sorted.len() {
            for second_index in first_index + 1..sorted.len() {
                let (a, b) = (sorted[first_index], sorted[second_index]);
                let ((a_low, a_high), (b_low, b_high)) = (a.span(axis.other()), b.span(axis.other()));
                if !(a_low < b_high + gap && b_low < a_high + gap) {
                    continue;
                }
                let (a_high, b_low) = (a.span(axis).1, b.span(axis).0);
                if b_low > a_high {
                    need(&mut keep, a_high, b_low, settings.min_gap_rails as usize);
                }
            }
        }
        // A corridor between two bands of the grid holds both paddings. What stands before the shared border stays
        // before it: a line with the clearance of a frame band, a label clear of the border as the choice of the
        // padding found it, a label sliding along its piece with the room to slide in. Past the border the later
        // band's padding holds what stands there.
        for corridor in shared.corridors.iter().filter(|corridor| corridor.axis == axis) {
            let (end, start) = (corridor.content_end, corridor.content_start);
            need(&mut keep, end, start, corridor.least.ceil() as usize);
            let border = start - corridor.after_border;
            let stays_before = |keep: &mut BTreeSet<i64>, at: f64, room: f64| {
                let line = at.floor();
                let count = (corridor.after_border + room + (at - line)).ceil().min(start - line);
                need(keep, line, start, count as usize);
            };
            for route in routes {
                for &(x, y) in &route.points {
                    let at = axis.pick(x, y) as f64;
                    if at > end && at < border {
                        stays_before(&mut keep, at, sizes.frame_clearance);
                    }
                }
            }
            for (label, run) in labels {
                let high = label.label_box.span(axis).1;
                if !(high > end && high < border) {
                    continue;
                }
                // A label sliding along its piece keeps to it: a piece across the border pins its label
                // (`compact_layout`), and the ends of any other piece before the border stay before it.
                if run.is_none_or(|run| run.axis != axis) {
                    stays_before(&mut keep, high, sizes.label_clearance * LABEL_BORDER_SHARE);
                }
            }
        }
        if keep.len() == before {
            break;
        }
    }
    // Margin at least margin, also at the edge of the slot layout: a line at the port of an edge node may land on rail 0.
    let padding = (sizes.margin as i64 - first).max(0);
    let mut new_position = Vec::with_capacity(layout_size + 1);
    let mut next = padding;
    for line in 0..=limit {
        new_position.push(next);
        if keep.contains(&line) {
            next += 1;
        }
    }
    AxisMapping { new_position }
}

/// Compacted layout of an evaluated candidate.
/// The part of a compacted piece a label may slide along: inside the margins at its ends, clear of the heads at the
/// target and at the source.
fn slide_span(run: &LabelRun, mapping: &AxisMapping, settings: &CompactionSettings) -> (f64, f64) {
    let forward = run.end >= run.start;
    let mut low = mapping.map(run.start.min(run.end)) + settings.label_inset_rails;
    let mut high = mapping.map(run.start.max(run.end)) - settings.label_inset_rails;
    let [start, end] = run.room;
    if forward {
        high -= end;
        low += start;
    } else {
        low += end;
        high -= start;
    }
    (low, high)
}

/// A label sliding along its compacted piece: the axis of the piece, and the part the label may take.
#[derive(Debug, Clone, Copy)]
struct Slide {
    axis: Axis,
    low: f64,
    high: f64,
    /// The part of the piece without the room of its heads: a label there is kept from a head by the head's box.
    bare: [f64; 2],
}

/// What a label must keep clear of after compaction: the nodes, the frame borders, and the other labels by a gap.
struct Room<'a> {
    node_boxes: &'a [Rect],
    frames: &'a [FrameRect],
    label_gap: f64,
    /// What a label keeps from a frame border: its share of the label clearance.
    border_clearance: f64,
}

impl Room<'_> {
    /// The label box lies on no node, nearer no frame border than its clearance and on no label of `others`.
    fn free(&self, candidate: &Rect, others: &[Rect]) -> bool {
        let on_node = self.node_boxes.iter().any(|node| candidate.meets(node, 0.0));
        let on_label = others.iter().any(|other| candidate.meets(other, -self.label_gap));
        !on_node && !across_border(candidate, self.frames, self.border_clearance) && !on_label
    }
}

/// A rectangle lies across a border of a frame, or nearer it than `clearance`: the border runs through its inside
/// widened by the clearance.
fn across_border(candidate: &Rect, frames: &[FrameRect], clearance: f64) -> bool {
    frames.iter().any(|frame| sides(frame).iter().any(|&(horizontal, line, from, to)| !side_clear_of(horizontal, line, from, to, candidate, clearance)))
}

/// Coordinates closer than this are one line.
const SAME_LINE: f64 = 1e-6;

/// The gap a label's piece crosses between the two nodes of its relation, along the piece: from the side of the
/// nearer node to the side of the farther one, both in the axis the label slides in. A frame around one node and not
/// the other stands in the gap: its border ends the free part of the gap on that side. None when the nodes overlap
/// along the axis.
fn free_gap(edge: usize, axis: Axis, graph: &DiagramGraph, node_boxes: &[Rect], frames: &[FrameRect]) -> Option<(f64, f64)> {
    let (source, target) = (graph.edges[edge].source, graph.edges[edge].target);
    let span = |node: usize| node_boxes[node].span(axis);
    let (first, second) = if span(source).1 <= span(target).0 {
        (source, target)
    } else if span(target).1 <= span(source).0 {
        (target, source)
    } else {
        return None;
    };
    let (mut start, mut end) = (span(first).1, span(second).0);
    for frame in frames.iter().filter(|frame| frame.container < graph.containers.len()) {
        let holds = |node: usize| graph.containers[frame.container].all_nodes.contains(&node);
        let (low, high) = frame.span(axis);
        match (holds(first), holds(second)) {
            (true, false) => start = start.max(high),
            (false, true) => end = end.min(low),
            _ => {}
        }
    }
    (end > start).then_some((start, end))
}

/// Labels of pieces that cross one gap between nodes stand on one level, the middle of its free part, when each of
/// them fits there — inside its piece, with the clearance from the ends of the gap, on no node, across no frame border
/// and on no other label; a label alone in its gap goes to the middle the same way. When the middle of the gap is not
/// free for all of them by the room of their heads along the pieces — a pair one way and back has a head at either
/// end —, they still stand in its middle when each keeps the clearance from the box of every head in `heads`, a label
/// beside a head moved away from its line as far as that asks. Else they stand in the middle of the part of the gap
/// every piece leaves free, a label kept from a head by the clearance alone, `relax` closer than the inset of its
/// piece. Otherwise the labels keep their places. `slides` — for every label, the piece it slides along after
/// compaction; none for a label held in place.
fn align_in_gaps(
    labels: &mut [PlacedLabel],
    slides: &[Option<Slide>],
    graph: &DiagramGraph,
    frames: &[FrameRect],
    room: &Room,
    heads: &[HeadBox],
    clearance: f64,
    relax: f64,
) {
    // Labels by gap, in the order of their first label.
    let mut groups: Vec<((Axis, f64, f64), Vec<usize>)> = Vec::new();
    for (index, slide) in slides.iter().enumerate() {
        let Some(slide) = slide else { continue };
        let Some((start, end)) = free_gap(labels[index].edge, slide.axis, graph, room.node_boxes, frames) else {
            continue;
        };
        let same = |&(axis, low, high): &(Axis, f64, f64)| {
            axis == slide.axis && (low - start).abs() < SAME_LINE && (high - end).abs() < SAME_LINE
        };
        match groups.iter_mut().find(|(gap, _)| same(gap)) {
            Some((_, members)) => members.push(index),
            None => groups.push(((slide.axis, start, end), vec![index])),
        }
    }
    for ((axis, start, end), members) in groups {
        let others: Vec<Rect> = labels
            .iter()
            .enumerate()
            .filter(|(index, _)| !members.contains(index))
            .map(|(_, label)| label.label_box)
            .collect();
        // Every label of the gap centred on `middle`, when each fits its piece — the part its heads leave, `slack`
        // past its ends, or, `bare`, the whole piece with the label clear of every head box —, and its room.
        let place = |middle: f64, slack: f64, bare: bool| -> Option<Vec<Rect>> {
            let mut moved: Vec<Rect> = Vec::with_capacity(members.len());
            for (place, &index) in members.iter().enumerate() {
                let b = labels[index].label_box;
                let (low, high) = b.span(axis);
                let candidate = b.moved(axis, middle - (low + high) / 2.0);
                let slide = slides[index].expect("a label of a gap slides");
                let (low, high) = candidate.span(axis);
                let within = match bare {
                    true => low >= slide.bare[0] && high <= slide.bare[1],
                    false => low >= slide.low - slack && high <= slide.high + slack,
                };
                if !within || low < start + clearance || high > end - clearance {
                    return None;
                }
                let candidate = if bare { clear_of_heads(candidate, heads, clearance)? } else { candidate };
                let later: Vec<Rect> = members[place + 1..].iter().map(|&other| labels[other].label_box).collect();
                let rest: Vec<Rect> = others.iter().chain(&moved).chain(&later).copied().collect();
                if !room.free(&candidate, &rest) {
                    return None;
                }
                moved.push(candidate);
            }
            Some(moved)
        };
        // The part of the gap every piece leaves free, its heads kept by the clearance.
        let common = members.iter().fold((start + clearance, end - clearance), |(low, high), &index| {
            let slide = slides[index].expect("a label of a gap slides");
            (low.max(slide.low - relax), high.min(slide.high + relax))
        });
        let middle = (start + end) / 2.0;
        let placed = place(middle, 0.0, false).or_else(|| place(middle, 0.0, true)).or_else(|| place((common.0 + common.1) / 2.0, relax, false));
        if let Some(moved) = placed {
            for (&index, candidate) in members.iter().zip(moved) {
                labels[index].label_box = candidate;
            }
        }
    }
}

/// The box a head takes at the end of a compacted route, with the line of its piece: its axis, and where it runs
/// across.
type HeadBox = (Rect, Axis, f64);

/// The box every head takes at the ends of the compacted routes.
fn head_boxes(graph: &DiagramGraph, route_points: &[Vec<(f64, f64)>]) -> Vec<HeadBox> {
    let mut boxes = Vec::new();
    for (extents, points) in graph.head_extents.iter().zip(route_points) {
        if points.len() < 2 {
            continue;
        }
        let ends = [(points[0], points[1]), (points[points.len() - 1], points[points.len() - 2])];
        for (&[along, across], (tip, toward)) in extents.iter().zip(ends) {
            if along <= 0.0 {
                continue;
            }
            let horizontal = (tip.1 - toward.1).abs() < SAME_LINE;
            let back = |from: f64, to: f64| if to >= from { from + along } else { from - along };
            let head = if horizontal {
                let x = back(tip.0, toward.0);
                Rect { x0: tip.0.min(x), x1: tip.0.max(x), y0: tip.1 - across, y1: tip.1 + across }
            } else {
                let y = back(tip.1, toward.1);
                Rect { x0: tip.0 - across, x1: tip.0 + across, y0: tip.1.min(y), y1: tip.1.max(y) }
            };
            boxes.push((head, if horizontal { Axis::Right } else { Axis::Down }, if horizontal { tip.1 } else { tip.0 }));
        }
    }
    boxes
}

/// The label box itself when it keeps the clearance from every head; else moved away from the line of the first head
/// it comes near — a wide head reaches across its line further than the clearance a label keeps from the line — until
/// it is clear, when it is then clear of every head; else none.
fn clear_of_heads(label: Rect, heads: &[HeadBox], clearance: f64) -> Option<Rect> {
    let near = |label: &Rect, head: &Rect| {
        label.x0 < head.x1 + clearance && head.x0 - clearance < label.x1 && label.y0 < head.y1 + clearance && head.y0 - clearance < label.y1
    };
    let Some(&(head, axis, line)) = heads.iter().find(|(head, _, _)| near(&label, head)) else { return Some(label) };
    // Away from the line of the head, across it.
    let ((low, high), (head_low, head_high)) = (label.span(axis.other()), head.span(axis.other()));
    let shift = match (low + high) / 2.0 < line {
        true => (head_low - clearance - high).min(0.0),
        false => (head_high + clearance - low).max(0.0),
    };
    let moved = label.moved(axis.other(), shift);
    (!heads.iter().any(|(head, _, _)| near(&moved, head))).then_some(moved)
}

/// A label that comes nearer a head than the clearance moves away from the line of the head until it is clear
/// (`clear_of_heads`), when the place there is free: on no node, across no frame border and on no other label.
fn clear_heads(labels: &mut [PlacedLabel], heads: &[HeadBox], room: &Room, clearance: f64) {
    for index in 0..labels.len() {
        let Some(moved) = clear_of_heads(labels[index].label_box, heads, clearance) else { continue };
        let others: Vec<Rect> = labels.iter().enumerate().filter(|&(other, _)| other != index).map(|(_, label)| label.label_box).collect();
        if room.free(&moved, &others) {
            labels[index].label_box = moved;
        }
    }
}

pub fn compact_layout(
    graph: &DiagramGraph,
    genes: &Genes,
    evaluation: &Evaluation,
    sizes: &RailSizes,
    settings: &CompactionSettings,
) -> CompactedLayout {
    let slots = &evaluation.router.slots;
    let routes: Vec<&Route> = evaluation.router.routes.iter().flatten().collect();
    let lanes: Vec<f64> = routes.iter().map(|route| evaluation.router.lane_offset(route.edge) / sizes.rail_pixels).collect();
    // The tightest frame padding variant where frames do not obstruct routes.
    let variants = &sizes.frame_pad_variants_pixels;
    let chosen_variant = variants
        .iter()
        .copied()
        .find(|&variant| {
            if graph.containers.is_empty() {
                return true;
            }
            let framing = frames_for(graph, genes, slots, &|_, value| value, sizes, variant);
            frames_fit(&framing.drawn(), &routes, &lanes, sizes.frame_clearance, sizes.label_clearance)
                && labels_clear(&framing.of_grid(graph), &evaluation.labels.placed, sizes.label_clearance * LABEL_BORDER_SHARE)
        })
        .unwrap_or(*variants.last().expect("a padding variant exists"));
    // Each frame keeps the lines of its own padding: the slack a band of the grid takes up to the next band may go.
    let framing = frames_for(graph, genes, slots, &|_, value| value, sizes, chosen_variant);
    let shared = SharedSides::of(graph, &framing.own, slots.empty_band_room, sizes);
    let lane_room: Vec<(bool, (i32, i32))> = evaluation.router.lane_cells().collect();
    // The rails the piece at each end of a route keeps for its corner and its head, with what its lane takes off it
    // (`lines::end_piece_room`): the corner moves along the piece by the lane of the piece beside it.
    let end_rails: Vec<[i32; 2]> = evaluation
        .router
        .routes
        .iter()
        .map(|route| {
            let Some(route) = route.as_ref().filter(|route| !graph.end_piece_room.is_empty() && route.points.len() > 2) else { return [0; 2] };
            let (points, drawn) = (&route.points, crate::routing::labels::drawn_points(&evaluation.router, route));
            let last = points.len() - 1;
            [(0, 1), (last, last - 1)].map(|(end, before)| {
                let ((ax, ay), (bx, by)) = (points[before], points[end]);
                let (dx, dy) = ((bx - ax).signum() as f64, (by - ay).signum() as f64);
                let length = (bx - ax).abs().max((by - ay).abs()) as f64;
                let along = (drawn[end].0 - drawn[before].0) * dx + (drawn[end].1 - drawn[before].1) * dy;
                let room = graph.end_piece_room[route.edge][usize::from(end != 0)] / sizes.rail_pixels;
                (room + (length - along).max(0.0) - crate::pixels::EPSILON).ceil() as i32
            })
        })
        .collect();
    // Piece under a label: the label is free along it. A part shorter than the label with margins keeps the label in place.
    let mut labels_with_runs: Vec<(PlacedLabel, Option<LabelRun>)> = evaluation
        .labels
        .placed
        .iter()
        .map(|label| {
            let run = evaluation.router.routes[label.edge]
                .as_ref()
                .and_then(|route| {
                    let band = graph.band(label.edge).map(|band| band.half);
                    label_run(label, route, sizes.label_clearance, band)
                })
                .map(|run| {
                    // Beside a band, a line that leaves the band's line to the far side stays behind the band.
                    let beside_band = graph.band(label.edge).is_some();
                    clip_by_crossing_routes(run, label, &routes, sizes.label_clearance, beside_band)
                })
                .map(|run| LabelRun { room: head_room(graph, label.edge, settings), ..run })
                .and_then(|run| {
                    let fits = |run: &LabelRun| {
                        let (low, high) = label.label_box.span(run.axis);
                        (run.end - run.start).abs() >= high - low + 2.0 * settings.label_inset_rails + run.room[1] + run.room[0]
                    };
                    // The stretch its relation has alone, when the label fits there; else the whole piece, and the
                    // picture's last label pass settles it (`pixel_labels::settle_clean_labels`).
                    let own = |edge: usize| edge == label.edge || label.fan.is_some_and(|fan| graph.fans[fan].edges.contains(&edge));
                    [clip_by_shared_routes(run, label, &routes, sizes.label_clearance, &own), run].into_iter().find(fits)
                });
            (label.clone(), run)
        })
        .map(|(label, run)| {
            // A piece across a border between two bands of the grid pins its label where the search put it: centred
            // on the piece, it would stand on the border or beside the later band's title.
            let across = run.is_some_and(|run| {
                shared.corridors.iter().any(|corridor| {
                    let border = corridor.content_start - corridor.after_border;
                    corridor.axis == run.axis && run.start.min(run.end) < border && border < run.start.max(run.end)
                })
            });
            (label, run.filter(|_| !across))
        })
        .collect();
    // A label sliding along its piece is no obstacle across the piece, so compaction may bring a node too close to it.
    // Such a label is pinned in place — an obstacle for the next compaction — and the layout is compacted again.
    let grid_frames = framing.drawn();
    let (maps, node_boxes, route_points, labels) = loop {
        let maps = [(Axis::Right, slots.width), (Axis::Down, slots.height)].map(|(axis, size)| {
            compact_axis(
                axis,
                size,
                &slots.node_boxes,
                &routes,
                &graph.band_rails,
                &slots.ports,
                &labels_with_runs,
                &framing.own,
                &framing.bands,
                &framing.strips,
                &shared,
                sizes,
                settings,
                &lane_room,
                &end_rails,
            )
        });
        let [map_x, map_y] = &maps;
        let map_box = |b: &Rect| Rect {
            x0: map_x.map(b.x0),
            y0: map_y.map(b.y0),
            x1: map_x.map(b.x1),
            y1: map_y.map(b.y1),
        };
        let node_boxes: Vec<Rect> = slots.node_boxes.iter().map(map_box).collect();
        // A label keeps its size: compaction moves its box, its low corner mapped, and never squeezes it, since the text
        // drawn in it keeps its width — a gap squeezed under the label would leave the letters outside their box.
        let move_box = |b: &Rect| {
            let (x0, y0) = (map_x.map(b.x0), map_y.map(b.y0));
            Rect { x0, y0, x1: x0 + (b.x1 - b.x0), y1: y0 + (b.y1 - b.y0) }
        };
        let route_points: Vec<Vec<(f64, f64)>> = evaluation
            .router
            .routes
            .iter()
            .map(|route| {
                route.as_ref().map_or_else(Vec::new, |route| {
                    route
                        .points
                        .iter()
                        .map(|&(x, y)| (map_x.map(x as f64), map_y.map(y as f64)))
                        .collect()
                })
            })
            .collect();
        // A label along a piece goes to the centre of the compacted piece, with margins at the ends and room for the arrowhead at the target.
        // Labels without a piece stay in place; a label along a piece avoids them and labels already placed.
        // Frames around the compacted nodes: a label prefers a place off their borders, other things being equal.
        let framing_now = frames_for(graph, genes, slots, &|axis, value| maps[axis as usize].map(value), sizes, chosen_variant);
        let frames_now = framing_now.drawn();
        let border_clearance = sizes.label_clearance * LABEL_BORDER_SHARE;
        let mut taken: Vec<Rect> = labels_with_runs
            .iter()
            .filter(|(_, run)| run.is_none())
            .map(|(label, _)| move_box(&label.label_box))
            .collect();
        let mut labels: Vec<PlacedLabel> = labels_with_runs
            .iter()
            .cloned()
            .map(|(mut label, run)| {
                let b = label.label_box;
                label.label_box = match run {
                    None => move_box(&b),
                    Some(run) => {
                        let mapping = &maps[run.axis as usize];
                        let (b_low, b_high) = b.span(run.axis);
                        let width = b_high - b_low;
                        let (low, high) = slide_span(&run, mapping, settings);
                        let place = |start: f64| {
                            let mut place = move_box(&b);
                            place.set_span(run.axis, (start, start + width));
                            place
                        };
                        let touches_node = |candidate: &Rect| node_boxes.iter().any(|node| candidate.meets(node, 0.0));
                        // Centre of the piece; if it touches a node — the place along the piece nearest to the centre that is free of
                        // nodes. The old place is useless after compaction: the label keeps no lines along the piece.
                        let center = (low + high) / 2.0 - width / 2.0;
                        let span = (high - width - low).max(0.0);
                        let mut offsets = vec![0.0];
                        let mut step = 0.25;
                        while step <= span + 0.25 {
                            offsets.push(-step);
                            offsets.push(step);
                            step += 0.25;
                        }
                        let gap = settings.label_gap_rails;
                        let overlaps_label = |candidate: &Rect| taken.iter().any(|other| candidate.meets(other, -gap));
                        let candidates: Vec<Rect> = offsets
                            .into_iter()
                            .map(|offset| place((center + offset).clamp(low, low + span)))
                            .collect();
                        // Off the frame borders by the label's share of the clearance; else across none.
                        let off_borders = |candidate: &Rect, clearance: f64| !across_border(candidate, &frames_now, clearance);
                        let chosen = [border_clearance, 0.0]
                            .into_iter()
                            .find_map(|clearance| {
                                candidates.iter().find(|candidate| !touches_node(candidate) && !overlaps_label(candidate) && off_borders(candidate, clearance))
                            })
                            .or_else(|| {
                                candidates
                                    .iter()
                                    .find(|candidate| !touches_node(candidate) && !overlaps_label(candidate))
                            })
                            .or_else(|| candidates.iter().find(|candidate| !touches_node(candidate)))
                            .copied()
                            .unwrap_or_else(|| {
                                let original = move_box(&b);
                                if touches_node(&original) {
                                    place(center)
                                } else {
                                    original
                                }
                            });
                        taken.push(chosen);
                        chosen
                    }
                };
                label
            })
            .collect();
        let heads = head_boxes(graph, &route_points);
        let slides: Vec<Option<Slide>> = labels_with_runs
            .iter()
            .map(|(_, run)| {
                run.map(|run| {
                    let mapping = &maps[run.axis as usize];
                    let (low, high) = slide_span(&run, mapping, settings);
                    let bare = slide_span(&LabelRun { room: [0.0; 2], ..run }, mapping, settings);
                    Slide { axis: run.axis, low, high, bare: [bare.0, bare.1] }
                })
            })
            .collect();
        let room = Room { node_boxes: &node_boxes, frames: &frames_now, label_gap: settings.label_gap_rails, border_clearance };
        // Beside a head a label keeps the clearance alone, not the whole inset of its piece.
        let relax = (settings.label_inset_rails - sizes.label_clearance).max(0.0);
        align_in_gaps(&mut labels, &slides, graph, &framing_now.joined, &room, &heads, sizes.label_clearance, relax);
        clear_heads(&mut labels, &heads, &room, sizes.label_clearance);
        // A label that slid onto a node, or onto another label — its piece leaves no place clear of them —, holds where
        // it stood, its rails kept, and the layout is compacted again: a label's text never covers another's. So does
        // one the squeezed piece leaves only across a frame border, or nearer it than its share of the clearance, while
        // it stood clear of every border on the grid: held, it keeps its rails and stays clear.
        let on_label = |index: usize| labels.iter().enumerate().any(|(other, label)| other != index && labels[index].label_box.meets(&label.label_box, 0.0));
        let onto_border = |index: usize| {
            across_border(&labels[index].label_box, &frames_now, border_clearance)
                && !across_border(&labels_with_runs[index].0.label_box, &grid_frames, border_clearance)
        };
        let blocked: Vec<usize> = labels
            .iter()
            .enumerate()
            .filter(|&(index, label)| {
                labels_with_runs[index].1.is_some()
                    && (node_boxes.iter().any(|node| label.label_box.meets(node, 0.0)) || (settings.label_holds_off_labels && on_label(index)) || onto_border(index))
            })
            .map(|(index, _)| index)
            .collect();
        if blocked.is_empty() {
            break (maps, node_boxes, route_points, labels);
        }
        for index in blocked {
            labels_with_runs[index].1 = None;
        }
    };
    // Frames again around compacted nodes with the same padding variant.
    let map_axis = |axis: Axis, value: f64| maps[axis as usize].map(value);
    let Framing { joined: mut frames, own, bands, .. } = frames_for(graph, genes, slots, &map_axis, sizes, chosen_variant);
    centre_shared_borders(graph, &own, &mut frames, &route_points, &labels, sizes);
    // The slots each node spans: its box widened down to the bottom of its last slot.
    let node_spans = slots
        .node_boxes
        .iter()
        .enumerate()
        .map(|(node, node_box)| {
            let last_row = (genes.row[node] + sizes.span_of(node) - 1) as usize;
            let span_bottom = (slots.row_starts[last_row] + sizes.node_height) as f64;
            Rect { y1: maps[Axis::Down as usize].map(span_bottom.max(node_box.y1)), ..node_boxes[node] }
        })
        .collect();
    // The ports the port plan placed stand as placed: the picture spreads only the sides it did not place.
    let mut side_ports = SidePorts::of_slots(slots, |node| sizes.span_of(node), map_axis);
    for &(node, side) in &evaluation.router.planned {
        side_ports[node][side] = None;
    }
    CompactedLayout {
        node_boxes,
        node_spans,
        route_points,
        labels,
        frames,
        bands,
        side_ports,
        lanes: evaluation.router.lane_places(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A label of the relation `edge` beside a vertical piece, its box from `top`, 1 rail high.
    fn label(edge: usize, x0: f64, top: f64) -> PlacedLabel {
        PlacedLabel {
            lines: vec![String::new()],
            technology: None,
            edge,
            label_box: Rect { x0, y0: top, x1: x0 + 3.0, y1: top + 1.0 },
            along_horizontal: false,
            penalty: 0.0,
            fan: None,
            fan_cover: None,
        }
    }

    /// A label beside a vertical line, the clearance off the line, but within the box of a wide head at its end: it
    /// moves away from the line until it keeps the clearance from the head too; a label clear of every head stays.
    #[test]
    fn a_label_keeps_the_clearance_from_a_head() {
        let head = [(Rect { x0: 9.0, y0: 0.0, x1: 11.0, y1: 1.5 }, Axis::Down, 10.0)];
        let beside = Rect { x0: 6.0, y0: 1.0, x1: 9.5, y1: 2.0 };
        let moved = clear_of_heads(beside, &head, 0.5).expect("a place clear of the head");
        assert_eq!((moved.x0, moved.x1, moved.y0), (5.0, 8.5, 1.0));
        let clear = Rect { x0: 6.0, y0: 2.0, x1: 9.5, y1: 3.0 };
        assert_eq!(clear_of_heads(clear, &head, 0.5).map(|b| b.x0), Some(6.0));
    }

    /// A store above, a desk in a frame below, a relation each way between them on two vertical pieces, with labels
    /// at two heights: both go to one level, the middle of the gap between the store and the frame's border. A label
    /// in the way keeps them where they were; a label alone in its gap goes to its middle; a pair whose heads take the
    /// ends of the gap stands in the middle of the part both leave free.
    #[test]
    fn labels_across_one_gap_stand_on_one_level_in_its_middle() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"store","name":"Store"},{"id":"desk","name":"Desk"},{"id":"dock","name":"Dock"}],
               "containers":[{"id":"office","label":"Office","contains":["desk"]}],
               "relations":[{"id":"stock","from":"store","to":"desk","label":"stock"},
                            {"id":"orders","from":"desk","to":"store","label":"orders"},
                            {"id":"ships","from":"dock","to":"store","label":"ships"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let node_boxes = [
            Rect { x0: 10.0, y0: 0.0, x1: 30.0, y1: 10.0 },
            Rect { x0: 10.0, y0: 30.0, x1: 30.0, y1: 40.0 },
            Rect { x0: 50.0, y0: 0.0, x1: 70.0, y1: 10.0 },
        ];
        let inner = node_boxes[1];
        let frame = FrameRect {
            container: 0,
            x0: 5.0,
            y0: 20.0,
            x1: 35.0,
            y1: 45.0,
            inner,
            title: crate::slots::TitleBox { x0: 6.0, y0: 21.0, width: 6.0, height: 2.0 },
        };
        let frames = [frame];
        let room = Room { node_boxes: &node_boxes, frames: &frames, label_gap: 0.5, border_clearance: 0.5 };
        let slide = Some(Slide { axis: Axis::Down, low: 11.0, high: 29.0, bare: [11.0, 29.0] });
        let middles = |labels: &[PlacedLabel]| labels.iter().map(|label| (label.label_box.y0 + label.label_box.y1) / 2.0).collect::<Vec<_>>();
        // The free part of the gap: from the store's bottom, 10, to the frame's top, 20.
        let mut labels = vec![label(0, 21.0, 12.0), label(1, 15.0, 22.0)];
        align_in_gaps(&mut labels, &[slide, slide], &graph, &frames, &room, &[], 1.0, 0.0);
        assert_eq!(middles(&labels), [15.0, 15.0]);
        // A third label where the two would go: they keep their places.
        let mut blocked = vec![label(0, 21.0, 12.0), label(1, 15.0, 22.0), label(2, 17.0, 14.5)];
        align_in_gaps(&mut blocked, &[slide, slide, None], &graph, &frames, &room, &[], 1.0, 0.0);
        assert_eq!(middles(&blocked), [12.5, 22.5, 15.0]);
        // A gap too narrow for the clearance: no move.
        let mut tight = vec![label(0, 21.0, 12.0), label(1, 15.0, 22.0)];
        align_in_gaps(&mut tight, &[slide, slide], &graph, &frames, &room, &[], 5.0, 0.0);
        assert_eq!(middles(&tight), [12.5, 22.5]);
        // A label alone in its gap goes to its middle; the dock beside the store has no gap to it.
        let mut lone = vec![label(0, 21.0, 12.0), label(2, 45.0, 4.0)];
        align_in_gaps(&mut lone, &[slide, Some(Slide { axis: Axis::Down, low: 1.0, high: 9.0, bare: [1.0, 9.0] })], &graph, &frames, &room, &[], 1.0, 0.0);
        assert_eq!(middles(&lone), [15.0, 4.5]);
        // One way and back, each with its head at the far end of the gap: the middle of the gap is not free for the
        // stock, whose head takes the lower part; both stand in the middle of the part both pieces leave free, kept
        // from the heads by the clearance alone. Without that relaxing they keep their places.
        let heads = [Some(Slide { axis: Axis::Down, low: 11.0, high: 15.25, bare: [11.0, 15.25] }), Some(Slide { axis: Axis::Down, low: 16.75, high: 19.0, bare: [16.75, 19.0] })];
        let mut pair = vec![label(0, 21.0, 12.0), label(1, 15.0, 17.0)];
        align_in_gaps(&mut pair, &heads, &graph, &frames, &room, &[], 1.0, 1.5);
        assert_eq!(middles(&pair), [16.0, 16.0]);
        let mut kept = vec![label(0, 21.0, 12.0), label(1, 15.0, 17.0)];
        align_in_gaps(&mut kept, &heads, &graph, &frames, &room, &[], 1.0, 0.0);
        assert_eq!(middles(&kept), [12.5, 17.5]);
        // The same pair whose pieces run the whole gap but for the boxes of their heads: both stand in the middle of
        // the gap, the label beside a wide head moved off its line until it keeps the clearance.
        let bare = [Some(Slide { bare: [11.0, 19.0], ..heads[0].unwrap() }), Some(Slide { bare: [11.0, 19.0], ..heads[1].unwrap() })];
        let wide = [(Rect { x0: 14.0, y0: 10.0, x1: 20.0, y1: 14.0 }, Axis::Down, 17.0)];
        let mut centred = vec![label(0, 21.0, 12.0), label(1, 15.0, 17.0)];
        align_in_gaps(&mut centred, &bare, &graph, &frames, &room, &wide, 1.0, 0.0);
        assert_eq!(middles(&centred), [15.0, 15.0]);
        assert_eq!((centred[0].label_box.x0, centred[1].label_box.x0), (21.0, 10.0));
    }

    /// A band label beside its band, off the outline, and one inside it lie on the band's piece only when the band's
    /// half is known; beside a band, a line that leaves its line to the far side bounds no label.
    #[test]
    fn a_band_label_lies_on_its_piece() {
        let route = Route {
            edge: 0,
            group: 0,
            source_port: 0,
            target_port: 0,
            source_port_key: (0, 0, 0),
            target_port_key: (0, 0, 0),
            source_side: 0,
            target_side: 2,
            crossings: Vec::new(),
            points: vec![(0, 10), (20, 10)],
            bends: 0,
            length: 20,
        };
        let (clearance, half) = (0.5, 0.75);
        let at = |y0: f64| PlacedLabel { label_box: Rect { x0: 4.0, y0, x1: 8.0, y1: y0 + 1.0 }, along_horizontal: true, ..label(0, 0.0, 0.0) };
        let beside = at(10.0 - clearance - half - 1.0);
        let inside = at(9.5);
        assert!(label_run(&beside, &route, clearance, None).is_none(), "off the outline it is no label of a line");
        assert!(label_run(&beside, &route, clearance, Some(half)).is_some());
        assert!(label_run(&inside, &route, clearance, Some(half)).is_some());
        let run = label_run(&beside, &route, clearance, Some(half)).unwrap();
        let down = Route { edge: 1, points: vec![(12, 10), (12, 20)], ..route.clone() };
        let routes = [&route, &down];
        assert_eq!((clip_by_crossing_routes(run, &beside, &routes, clearance, true).end), 20.0, "the line leaves below, the label stands above");
        assert_eq!((clip_by_crossing_routes(run, &beside, &routes, clearance, false).end), 12.0 - clearance);
        // A relation sharing the line up to its turn at 12 — a trunk — bounds the run past its end, the label's middle
        // on it: the label slides on the stretch its line has alone; a fan's shared label owns the trunk.
        let trunk = Route { edge: 1, points: vec![(0, 10), (12, 10), (12, 20)], ..route.clone() };
        let shared = [&route, &trunk];
        let alone = clip_by_shared_routes(run, &beside, &shared, clearance, &|edge| edge == 0);
        assert_eq!((alone.start, alone.end), (12.0 + clearance, 20.0));
        let fan = clip_by_shared_routes(run, &beside, &shared, clearance, &|_| true);
        assert_eq!((fan.start, fan.end), (0.0, 20.0));
    }
}
