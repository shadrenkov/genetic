//! The rough score of the quick mode: a layout priced by its slots alone, with no route laid. Every relation is a
//! straight or an L-shaped line between the boxes of its ends; it pays its length, its bend, the lines it crosses and
//! the boxes it runs through at the prices of the score. The terms that need no route — direction, the content of
//! frames, flows, size — are the score's own (`score::direction_price`, `layout_terms`, `size_terms`).

use crate::blocks::{label_corridor_needs, plan_fan_blocks};
use crate::genes::Laying;
use crate::graph::DiagramGraph;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::pixels::Rect;
use crate::score::{Score, direction_price, layout_terms, size_terms};
use crate::slots::{CorridorNeeds, PortPlaces, build_slot_layout};

/// A rough line: its points in rails, from the source to the target.
type Line = Vec<(f64, f64)>;

/// What the rough score reads: the diagram, the sizes, the settings, and the room the label of each branch of a strict
/// fan takes at its ends (`flows::strict_branch_rooms`), as the routing reserves it.
pub struct Rough<'a> {
    graph: &'a DiagramGraph,
    sizes: &'a RailSizes,
    settings: &'a Settings,
    branch_rooms: Vec<[i32; 2]>,
}

impl<'a> Rough<'a> {
    pub fn new(graph: &'a DiagramGraph, sizes: &'a RailSizes, settings: &'a Settings) -> Rough<'a> {
        Rough { graph, sizes, settings, branch_rooms: crate::flows::strict_branch_rooms(graph, sizes, settings) }
    }
}

/// The rough score of a layout: lower is better, on the scale of the score.
pub fn rough_score(context: &Rough, genes: &Laying) -> f64 {
    rough_parts(context, genes).iter().map(|(_, value)| value).sum()
}

/// The terms of the rough score, by the names of the score's terms. The slots are laid out as for the routing: the
/// corridors hold the spines of fan blocks, the trunks of strict fans and the labels between columns.
pub fn rough_parts(context: &Rough, genes: &Laying) -> Vec<(&'static str, f64)> {
    let (graph, sizes, settings) = (context.graph, context.sizes, context.settings);
    let fan_plan = plan_fan_blocks(graph, genes, sizes, settings);
    let trunk_rails = crate::flows::strict_trunk_needs(graph, genes, sizes.port_straight, &context.branch_rooms);
    let label_rails = label_corridor_needs(graph, genes, sizes, settings, &fan_plan.blocks);
    let needs = CorridorNeeds {
        fan_rails: &fan_plan.corridor_rails,
        label_column_rails: &label_rails,
        trunk_rails: &trunk_rails,
        empty_band_rails: settings.grid.empty_band_pixels / sizes.rail_pixels,
        ports: PortPlaces::of(&settings.routing),
    };
    let slots = build_slot_layout(graph, genes, &needs, sizes);
    let prices = &settings.score;
    let costs = &prices.costs;
    let boxes = &slots.node_boxes;
    let lines: Vec<Option<Line>> = graph
        .edges
        .iter()
        .map(|edge| (edge.source != edge.target).then(|| rough_line(&boxes[edge.source], &boxes[edge.target])))
        .collect();
    let (mut direction, mut length, mut bends, mut through, mut crossed, mut unlabelled) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (index, line) in lines.iter().enumerate() {
        direction += direction_price(graph, prices, &genes.row, &genes.column, index).0;
        let Some(line) = line else { continue };
        let importance = prices.importance(graph, index);
        let long: f64 = line.windows(2).map(|pair| (pair[0].0 - pair[1].0).abs() + (pair[0].1 - pair[1].1).abs()).sum();
        length += long * costs.length * importance * prices.length_factor(graph, index);
        let turns: f64 = (0..line.len() - 2).map(|made| prices.bend(made)).sum();
        bends += turns * importance * prices.bend_factor(graph, index);
        // A line through the box of another node: the router goes round it, two bends more.
        let edge = &graph.edges[index];
        let boxes_crossed = (0..graph.real_nodes)
            .filter(|&node| node != edge.source && node != edge.target)
            .filter(|&node| line.windows(2).any(|pair| runs_through(pair[0], pair[1], &boxes[node])))
            .count();
        through += boxes_crossed as f64 * (prices.bend(0) + prices.bend(1)) * importance * prices.bend_factor(graph, index);
        // A label needs a straight piece as long as the label along it, its insets at both ends; a relation of a fan
        // block carries its label on the branch, in the room the spine keeps.
        if edge.fan.is_none_or(|fan| !fan_plan.blocks.contains_key(&fan)) {
            let shapes = sizes.edge_label_shapes(edge.label.as_deref(), edge.technology.as_deref());
            let along = |horizontal: bool| {
                shapes.iter().map(|shape| if horizontal { shape.width } else { shape.height }).reduce(f64::min)
                    .map(|along| along + 2.0 * settings.labels.end_inset)
            };
            if let (Some(across_columns), Some(across_rows)) = (along(true), along(false)) {
                let fits = line.windows(2).any(|pair| {
                    let (dx, dy) = ((pair[0].0 - pair[1].0).abs(), (pair[0].1 - pair[1].1).abs());
                    if dy == 0.0 { dx >= across_columns } else { dy >= across_rows }
                });
                if !fits {
                    unlabelled += costs.label_missing;
                }
            }
        }
    }
    // Crossings of lines with no end in common, at the larger importance of the two.
    for first in 0..lines.len() {
        let Some(first_line) = &lines[first] else { continue };
        for second in first + 1..lines.len() {
            let Some(second_line) = &lines[second] else { continue };
            let (one, other) = (&graph.edges[first], &graph.edges[second]);
            if [one.source, one.target].iter().any(|end| *end == other.source || *end == other.target) {
                continue;
            }
            let crossings = crossings(first_line, second_line);
            if crossings > 0 {
                let importance = prices.importance(graph, first).max(prices.importance(graph, second));
                crossed += crossings as f64 * costs.crossing * importance;
            }
        }
    }
    let mut score = Score::default();
    layout_terms(graph, genes, &slots, prices, &mut score);
    let rounded: Vec<Vec<(i32, i32)>> = lines
        .iter()
        .flatten()
        .map(|line| line.iter().map(|&(x, y)| (x.round() as i32, y.round() as i32)).collect())
        .collect();
    let points: Vec<&[(i32, i32)]> = rounded.iter().map(Vec::as_slice).collect();
    size_terms(graph, genes, &slots, &points, prices, &mut score);
    let mut parts = vec![
        ("length", length),
        ("bends", bends),
        ("through", through),
        ("crossings", crossed),
        ("direction", direction),
        ("labelMissing", unlabelled),
    ];
    parts.extend(score.parts);
    parts
}

/// The rough line between two boxes: straight across the span they share, else out of the side of the source that
/// faces the target and into the side of the target that faces the source, with one bend.
fn rough_line(source: &Rect, target: &Rect) -> Line {
    let middle = |rect: &Rect| ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0);
    let (across_x, across_y) = ((source.x0.max(target.x0), source.x1.min(target.x1)), (source.y0.max(target.y0), source.y1.min(target.y1)));
    if across_x.0 < across_x.1 {
        let x = (across_x.0 + across_x.1) / 2.0;
        return if target.y0 >= source.y1 { vec![(x, source.y1), (x, target.y0)] } else { vec![(x, source.y0), (x, target.y1)] };
    }
    if across_y.0 < across_y.1 {
        let y = (across_y.0 + across_y.1) / 2.0;
        return if target.x0 >= source.x1 { vec![(source.x1, y), (target.x0, y)] } else { vec![(source.x0, y), (target.x1, y)] };
    }
    let ((_, source_y), (target_x, _)) = (middle(source), middle(target));
    let start_x = if target.x0 >= source.x1 { source.x1 } else { source.x0 };
    let end_y = if target.y0 >= source.y1 { target.y0 } else { target.y1 };
    vec![(start_x, source_y), (target_x, source_y), (target_x, end_y)]
}

/// Whether a straight piece, vertical or horizontal, runs through the inside of a box.
fn runs_through(from: (f64, f64), to: (f64, f64), rect: &Rect) -> bool {
    let (x0, x1) = (from.0.min(to.0), from.0.max(to.0));
    let (y0, y1) = (from.1.min(to.1), from.1.max(to.1));
    if x0 == x1 {
        rect.x0 < x0 && x0 < rect.x1 && y0.max(rect.y0) < y1.min(rect.y1)
    } else {
        rect.y0 < y0 && y0 < rect.y1 && x0.max(rect.x0) < x1.min(rect.x1)
    }
}

/// The points where a piece of one line crosses a piece of the other across its inside.
fn crossings(first: &Line, second: &Line) -> usize {
    let mut count = 0;
    for one in first.windows(2) {
        for other in second.windows(2) {
            let (across, along) = if one[0].0 == one[1].0 { (one, other) } else { (other, one) };
            // `across` is vertical, `along` horizontal; parallel pieces do not cross.
            if across[0].0 != across[1].0 || along[0].1 != along[1].1 {
                continue;
            }
            let (x, y) = (across[0].0, along[0].1);
            let (x0, x1) = (along[0].0.min(along[1].0), along[0].0.max(along[1].0));
            let (y0, y1) = (across[0].1.min(across[1].1), across[0].1.max(across[1].1));
            if x0 < x && x < x1 && y0 < y && y < y1 {
                count += 1;
            }
        }
    }
    count
}
