//! Compaction of the found layout around the already routed relations. This is not a search: composition, routes and
//! labels stay, only redundant rails and paddings go.
//!
//! 1. Frame padding: the tightest variant where no frame border runs along a route segment,
//!    lies on a bend or crosses a frame title.
//! 2. Rail compaction: grid lines holding nothing needed are removed — no cross route segment,
//!    node, straight port piece, label, frame band or room between a frame and its nodes. An inner
//!    segment stays at least min_run long, the gap between nodes at least min_gap.

use crate::evaluation::Evaluation;
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::grid::{FrameRect, NodeBox, Port, frame_around};
use crate::labels::{LabelBox, PlacedLabel};
use crate::router::Route;
use crate::settings::CompactionSettings;
use crate::sizes::RailSizes;
use std::collections::BTreeSet;

/// Layout after compaction, in fractional rails.
pub struct CompactedLayout {
    pub node_boxes: Vec<NodeBox>,
    /// Route bends of each relation.
    pub route_points: Vec<Vec<(f64, f64)>>,
    pub labels: Vec<PlacedLabel>,
    pub frames: Vec<FrameRect>,
}

/// Route piece under a label: end coordinates along the piece and the piece line.
#[derive(Debug, Clone, Copy)]
struct LabelRun {
    horizontal: bool,
    start: f64,
    end: f64,
    line: f64,
}

fn integer_range(from: f64, to: f64) -> std::ops::RangeInclusive<i64> {
    (from.floor() as i64)..=(to.ceil() as i64)
}

/// Frames from container cell rectangles and paddings of variant pad_step_pixels. The rectangle includes
/// same_size stretching, so a frame may enclose empty cells. Cell coordinates are grid column and row
/// starts; map_x and map_y convert them to compacted ones.
fn frames_for(
    graph: &DiagramGraph,
    genes: &Genes,
    grid: &crate::grid::RailGrid,
    map: &dyn Fn(bool, f64) -> f64,
    sizes: &RailSizes,
    pad_step_pixels: f64,
) -> Vec<FrameRect> {
    let rects = crate::flows::container_rects(graph, genes);
    let offsets = sizes.frame_offsets(graph, &rects, Some(pad_step_pixels));
    rects
        .iter()
        .enumerate()
        .map(|(index, rect)| {
            let inner = NodeBox {
                x0: map(true, grid.column_starts[rect.first_column as usize] as f64),
                y0: map(false, grid.row_starts[rect.first_row as usize] as f64),
                x1: map(
                    true,
                    (grid.column_starts[rect.last_column as usize] + sizes.node_width) as f64,
                ),
                y1: map(
                    false,
                    (grid.row_starts[rect.last_row as usize] + sizes.node_height) as f64,
                ),
            };
            frame_around(index, inner, &offsets[index])
        })
        .collect()
}

/// Whether a frame variant fits: borders do not run along routes or lie on bends, routes do not touch titles.
fn frames_fit(
    frames: &[FrameRect],
    routes: &[&Route],
    clearance: f64,
    title_clearance: f64,
) -> bool {
    for frame in frames {
        // Frame sides: horizontal or not, line, from and to.
        let sides = [
            (true, frame.y0, frame.x0, frame.x1),
            (true, frame.y1, frame.x0, frame.x1),
            (false, frame.x0, frame.y0, frame.y1),
            (false, frame.x1, frame.y0, frame.y1),
        ];
        for route in routes {
            let points: Vec<(f64, f64)> = route
                .points
                .iter()
                .map(|&(x, y)| (x as f64, y as f64))
                .collect();
            for pair in points.windows(2) {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let horizontal = ay == by;
                for &(side_horizontal, line, from, to) in &sides {
                    if side_horizontal != horizontal {
                        continue;
                    }
                    let position = if horizontal { ay } else { ax };
                    let (low, high) = if horizontal {
                        (ax.min(bx), ax.max(bx))
                    } else {
                        (ay.min(by), ay.max(by))
                    };
                    if (position - line).abs() < clearance && high > from && low < to {
                        return false;
                    }
                }
            }
            for &(x, y) in points.iter().skip(1).take(points.len().saturating_sub(2)) {
                for &(side_horizontal, line, from, to) in &sides {
                    let distance = if side_horizontal {
                        (y - line).abs()
                    } else {
                        (x - line).abs()
                    };
                    let along = if side_horizontal { x } else { y };
                    if distance < clearance && along > from - clearance && along < to + clearance {
                        return false;
                    }
                }
            }
            let title = frame.title;
            for pair in points.windows(2) {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                if ax.max(bx) >= title.x0 - title_clearance
                    && ax.min(bx) <= title.x0 + title.width + title_clearance
                    && ay.max(by) >= title.y0 - title_clearance
                    && ay.min(by) <= title.y0 + title.height + title_clearance
                {
                    return false;
                }
            }
        }
    }
    true
}

/// Route piece under a label: horizontal — the label is above or below it, vertical — beside it.
fn label_run(label: &PlacedLabel, route: &Route, clearance: f64) -> Option<LabelRun> {
    const EPSILON: f64 = 1e-6;
    let label_box = label.label_box;
    for pair in route.points.windows(2) {
        let ((ax, ay), (bx, by)) = (
            (pair[0].0 as f64, pair[0].1 as f64),
            (pair[1].0 as f64, pair[1].1 as f64),
        );
        if label.along_horizontal && ay == by {
            let on_line = (label_box.y1 + clearance - ay).abs() < EPSILON
                || (label_box.y0 - clearance - ay).abs() < EPSILON;
            let center = (label_box.x0 + label_box.x1) / 2.0;
            if on_line && center >= ax.min(bx) - EPSILON && center <= ax.max(bx) + EPSILON {
                return Some(LabelRun {
                    horizontal: true,
                    start: ax,
                    end: bx,
                    line: ay,
                });
            }
        }
        if !label.along_horizontal && ax == bx {
            let on_line = (label_box.x1 + clearance - ax).abs() < EPSILON
                || (label_box.x0 - clearance - ax).abs() < EPSILON;
            let center = (label_box.y0 + label_box.y1) / 2.0;
            if on_line && center >= ay.min(by) - EPSILON && center <= ay.max(by) + EPSILON {
                return Some(LabelRun {
                    horizontal: false,
                    start: ay,
                    end: by,
                    line: ax,
                });
            }
        }
    }
    None
}

/// Part of the piece under a label between cross route segments: the label stays where assignment
/// put it and does not run onto a fan spine or a foreign line.
fn clip_by_crossing_routes(
    run: LabelRun,
    label: &PlacedLabel,
    routes: &[&Route],
    clearance: f64,
) -> LabelRun {
    let label_box = label.label_box;
    let center = if run.horizontal {
        (label_box.x0 + label_box.x1) / 2.0
    } else {
        (label_box.y0 + label_box.y1) / 2.0
    };
    let (mut low, mut high) = (run.start.min(run.end), run.start.max(run.end));
    for route in routes {
        for pair in route.points.windows(2) {
            let ((ax, ay), (bx, by)) = (
                (pair[0].0 as f64, pair[0].1 as f64),
                (pair[1].0 as f64, pair[1].1 as f64),
            );
            let across = if run.horizontal { ax == bx } else { ay == by };
            if !across {
                continue;
            }
            let at = if run.horizontal { ax } else { ay };
            let (from, to) = if run.horizontal {
                (ay.min(by), ay.max(by))
            } else {
                (ax.min(bx), ax.max(bx))
            };
            if run.line < from || run.line > to || at <= low || at >= high {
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

/// Required lines of an axis: x — vertical grid lines, y — horizontal ones.
#[allow(clippy::too_many_arguments)]
fn essential_lines(
    along_x: bool,
    node_boxes: &[NodeBox],
    routes: &[&Route],
    ports: &[Port],
    labels: &[(PlacedLabel, Option<LabelRun>)],
    frames: &[FrameRect],
    sizes: &RailSizes,
    limit: i64,
) -> BTreeSet<i64> {
    let mut keep = BTreeSet::new();
    let low = |b: &NodeBox| if along_x { b.x0 } else { b.y0 };
    let high = |b: &NodeBox| if along_x { b.x1 } else { b.y1 };
    for node_box in node_boxes {
        keep.extend(integer_range(low(node_box), high(node_box)));
    }
    for route in routes {
        for pair in route.points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            // A segment across the axis keeps its line; bends keep theirs.
            if if along_x { ax == bx } else { ay == by } {
                keep.insert(if along_x { ax } else { ay } as i64);
            }
        }
        for &(x, y) in &route.points {
            keep.insert(if along_x { x } else { y } as i64);
        }
        // Straight port pieces keep all their lines.
        for port in [&ports[route.source_port], &ports[route.target_port]] {
            let along = if along_x {
                port.side == 0 || port.side == 2
            } else {
                port.side == 1 || port.side == 3
            };
            if !along {
                continue;
            }
            let start = if along_x { port.x } else { port.y } as i64;
            let sign = if along_x {
                if port.side == 0 { 1 } else { -1 }
            } else if port.side == 1 {
                1
            } else {
                -1
            };
            for step in 0..=sizes.port_straight as i64 {
                keep.insert(start + sign * step);
            }
        }
    }
    // A label along its piece keeps no lines — it needs the piece length and is centred on it after
    // compaction. Across the piece a label keeps its lines.
    let clearance = sizes.label_clearance;
    for (label, run) in labels {
        if run.is_some_and(|run| run.horizontal == along_x) {
            continue;
        }
        let b = label.label_box;
        let (from, to) = if along_x { (b.x0, b.x1) } else { (b.y0, b.y1) };
        keep.extend(integer_range(from - clearance, to + clearance));
    }
    let frame_clearance = sizes.frame_clearance;
    for frame in frames {
        let (outer_low, outer_high) = if along_x {
            (frame.x0, frame.x1)
        } else {
            (frame.y0, frame.y1)
        };
        let (inner_low, inner_high) = if along_x {
            (frame.inner.x0, frame.inner.x1)
        } else {
            (frame.inner.y0, frame.inner.y1)
        };
        keep.extend(integer_range(outer_low - frame_clearance, inner_low));
        keep.extend(integer_range(inner_high, outer_high + frame_clearance));
        let title = frame.title;
        let (title_low, title_high) = if along_x {
            (title.x0, title.x0 + title.width)
        } else {
            (title.y0, title.y0 + title.height)
        };
        keep.extend(integer_range(title_low - clearance, title_high + clearance));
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
    along_x: bool,
    grid_size: usize,
    node_boxes: &[NodeBox],
    routes: &[&Route],
    ports: &[Port],
    labels: &[(PlacedLabel, Option<LabelRun>)],
    frames: &[FrameRect],
    sizes: &RailSizes,
    settings: &CompactionSettings,
) -> AxisMapping {
    let limit = grid_size as i64;
    let mut keep = essential_lines(
        along_x, node_boxes, routes, ports, labels, frames, sizes, limit,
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
                let along_axis = if along_x { ay == by } else { ax == bx };
                if !along_axis {
                    continue;
                }
                let at_end = index == 0 || index == points.len() - 2;
                let (a, b) = if along_x { (ax, bx) } else { (ay, by) };
                need(
                    &mut keep,
                    a as f64,
                    b as f64,
                    if at_end {
                        sizes.port_straight
                    } else {
                        sizes.min_run
                    } as usize,
                );
            }
        }
        // A piece under a label holds the label with margins and room for the arrowhead.
        for (label, run) in labels {
            let Some(run) = run.filter(|run| run.horizontal == along_x) else {
                continue;
            };
            let b = label.label_box;
            let length = if along_x { b.x1 - b.x0 } else { b.y1 - b.y0 }
                + 2.0 * settings.label_inset_rails
                + settings.arrow_rails;
            need(&mut keep, run.start, run.end, length.ceil() as usize);
        }
        // Neighbouring nodes on the axis: no closer than min_gap lines.
        let mut sorted: Vec<&NodeBox> = node_boxes.iter().collect();
        sorted.sort_by(|a, b| {
            if along_x {
                a.x0.total_cmp(&b.x0)
            } else {
                a.y0.total_cmp(&b.y0)
            }
        });
        for first_index in 0..sorted.len() {
            for second_index in first_index + 1..sorted.len() {
                let (a, b) = (sorted[first_index], sorted[second_index]);
                let overlap = if along_x {
                    a.y0 < b.y1 && b.y0 < a.y1
                } else {
                    a.x0 < b.x1 && b.x0 < a.x1
                };
                if !overlap {
                    continue;
                }
                let (a_high, b_low) = if along_x { (a.x1, b.x0) } else { (a.y1, b.y0) };
                if b_low > a_high {
                    need(&mut keep, a_high, b_low, settings.min_gap_rails as usize);
                }
            }
        }
        if keep.len() == before {
            break;
        }
    }
    // Margin at least margin, also at the grid edge: a line at the port of an edge node may land on rail 0.
    let padding = (sizes.margin as i64 - first).max(0);
    let mut new_position = Vec::with_capacity(grid_size + 1);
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
pub fn compact_layout(
    graph: &DiagramGraph,
    genes: &Genes,
    evaluation: &Evaluation,
    sizes: &RailSizes,
    settings: &CompactionSettings,
) -> CompactedLayout {
    let grid = &evaluation.router.grid;
    let routes: Vec<&Route> = evaluation.router.routes.iter().flatten().collect();
    // The tightest frame padding variant where frames do not obstruct routes.
    let variants = &sizes.frame_pad_variants_pixels;
    let chosen_variant = variants
        .iter()
        .copied()
        .find(|&variant| {
            graph.containers.is_empty()
                || frames_fit(
                    &frames_for(graph, genes, grid, &|_, value| value, sizes, variant),
                    &routes,
                    sizes.frame_clearance,
                    sizes.label_clearance,
                )
        })
        .unwrap_or(*variants.last().expect("a padding variant exists"));
    let frames = frames_for(graph, genes, grid, &|_, value| value, sizes, chosen_variant);
    // Piece under a label: the label is free along it. A part shorter than the label with margins keeps the label in place.
    let mut labels_with_runs: Vec<(PlacedLabel, Option<LabelRun>)> = evaluation
        .labels
        .placed
        .iter()
        .map(|label| {
            let run = evaluation.router.routes[label.edge]
                .as_ref()
                .and_then(|route| label_run(label, route, sizes.label_clearance))
                .map(|run| clip_by_crossing_routes(run, label, &routes, sizes.label_clearance))
                .filter(|run| {
                    let b = label.label_box;
                    let width = if run.horizontal {
                        b.x1 - b.x0
                    } else {
                        b.y1 - b.y0
                    };
                    (run.end - run.start).abs()
                        >= width + 2.0 * settings.label_inset_rails + settings.arrow_rails
                });
            (label.clone(), run)
        })
        .collect();
    // A label sliding along its piece is no obstacle across the piece, so compaction may bring a node too close to it.
    // Such a label is pinned in place — an obstacle for the next compaction — and the layout is compacted again.
    let (map_x, map_y, node_boxes, route_points, labels) = loop {
        let map_x = compact_axis(
            true,
            grid.width,
            &grid.node_boxes,
            &routes,
            &grid.ports,
            &labels_with_runs,
            &frames,
            sizes,
            settings,
        );
        let map_y = compact_axis(
            false,
            grid.height,
            &grid.node_boxes,
            &routes,
            &grid.ports,
            &labels_with_runs,
            &frames,
            sizes,
            settings,
        );
        let map_box = |b: &NodeBox| NodeBox {
            x0: map_x.map(b.x0),
            y0: map_y.map(b.y0),
            x1: map_x.map(b.x1),
            y1: map_y.map(b.y1),
        };
        let node_boxes: Vec<NodeBox> = grid.node_boxes.iter().map(map_box).collect();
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
        let map_label_box = |b: &LabelBox| LabelBox {
            x0: map_x.map(b.x0),
            y0: map_y.map(b.y0),
            x1: map_x.map(b.x1),
            y1: map_y.map(b.y1),
        };
        // Frames around the compacted nodes: a label prefers a place off their borders, other things being equal.
        let frames_now = frames_for(
            graph,
            genes,
            grid,
            &|along_x, value| if along_x { map_x.map(value) } else { map_y.map(value) },
            sizes,
            chosen_variant,
        );
        let touches_frame = |candidate: &LabelBox| {
            frames_now.iter().any(|frame| {
                let across_x = candidate.x0 < frame.x1 && frame.x0 < candidate.x1;
                let across_y = candidate.y0 < frame.y1 && frame.y0 < candidate.y1;
                (across_y
                    && [frame.x0, frame.x1]
                        .iter()
                        .any(|&x| candidate.x0 < x && x < candidate.x1))
                    || (across_x
                        && [frame.y0, frame.y1]
                            .iter()
                            .any(|&y| candidate.y0 < y && y < candidate.y1))
            })
        };
        let mut taken: Vec<LabelBox> = labels_with_runs
            .iter()
            .filter(|(_, run)| run.is_none())
            .map(|(label, _)| map_label_box(&label.label_box))
            .collect();
        let labels: Vec<PlacedLabel> = labels_with_runs
            .iter()
            .cloned()
            .map(|(mut label, run)| {
                let b = label.label_box;
                label.label_box = match run {
                    None => LabelBox {
                        x0: map_x.map(b.x0),
                        y0: map_y.map(b.y0),
                        x1: map_x.map(b.x1),
                        y1: map_y.map(b.y1),
                    },
                    Some(run) => {
                        let mapping = if run.horizontal { &map_x } else { &map_y };
                        let width = if run.horizontal {
                            b.x1 - b.x0
                        } else {
                            b.y1 - b.y0
                        };
                        let forward = run.end >= run.start;
                        let mut low = mapping.map(run.start.min(run.end)) + settings.label_inset_rails;
                        let mut high = mapping.map(run.start.max(run.end)) - settings.label_inset_rails;
                        if forward {
                            high -= settings.arrow_rails;
                        } else {
                            low += settings.arrow_rails;
                        }
                        let place = |start: f64| {
                            if run.horizontal {
                                LabelBox {
                                    x0: start,
                                    x1: start + width,
                                    y0: map_y.map(b.y0),
                                    y1: map_y.map(b.y1),
                                }
                            } else {
                                LabelBox {
                                    x0: map_x.map(b.x0),
                                    x1: map_x.map(b.x1),
                                    y0: start,
                                    y1: start + width,
                                }
                            }
                        };
                        let touches_node = |candidate: &LabelBox| {
                            node_boxes.iter().any(|node| {
                                candidate.x0 < node.x1
                                    && node.x0 < candidate.x1
                                    && candidate.y0 < node.y1
                                    && node.y0 < candidate.y1
                            })
                        };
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
                        let overlaps_label = |candidate: &LabelBox| {
                            taken.iter().any(|other| {
                                candidate.x0 < other.x1 + gap
                                    && other.x0 < candidate.x1 + gap
                                    && candidate.y0 < other.y1 + gap
                                    && other.y0 < candidate.y1 + gap
                            })
                        };
                        let candidates: Vec<LabelBox> = offsets
                            .into_iter()
                            .map(|offset| place((center + offset).clamp(low, low + span)))
                            .collect();
                        let chosen = candidates
                            .iter()
                            .find(|candidate| {
                                !touches_node(candidate) && !overlaps_label(candidate) && !touches_frame(candidate)
                            })
                            .or_else(|| {
                                candidates
                                    .iter()
                                    .find(|candidate| !touches_node(candidate) && !overlaps_label(candidate))
                            })
                            .or_else(|| candidates.iter().find(|candidate| !touches_node(candidate)))
                            .copied()
                            .unwrap_or_else(|| {
                                let original = LabelBox {
                                    x0: map_x.map(b.x0),
                                    y0: map_y.map(b.y0),
                                    x1: map_x.map(b.x1),
                                    y1: map_y.map(b.y1),
                                };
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
        let blocked: Vec<usize> = labels
            .iter()
            .enumerate()
            .filter(|&(index, label)| {
                labels_with_runs[index].1.is_some()
                    && node_boxes.iter().any(|node| {
                        let b = &label.label_box;
                        b.x0 < node.x1 && node.x0 < b.x1 && b.y0 < node.y1 && node.y0 < b.y1
                    })
            })
            .map(|(index, _)| index)
            .collect();
        if blocked.is_empty() {
            break (map_x, map_y, node_boxes, route_points, labels);
        }
        for index in blocked {
            labels_with_runs[index].1 = None;
        }
    };
    // Frames again around compacted nodes with the same padding variant.
    let map_axis = |along_x: bool, value: f64| {
        if along_x {
            map_x.map(value)
        } else {
            map_y.map(value)
        }
    };
    let frames = frames_for(graph, genes, grid, &map_axis, sizes, chosen_variant);
    CompactedLayout {
        node_boxes,
        route_points,
        labels,
        frames,
    }
}
