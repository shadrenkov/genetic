//! Layout score and defects. The score is a sum of "metric × weight" penalties; lower is better.
//! A defect names the culprits: nodes, relations, containers. The search picks mutations by defects.

use crate::genes::Genes;
use crate::graph::{DiagramGraph, Fan, FanDirection};
use crate::grid::{FrameRect, RailGrid, used_extent};
use crate::labels::LabelPlacement;
use crate::router::Router;
use crate::settings::{FrameAlignBy, ScoreSettings, SizeCosts};
use crate::sizes::container_cell_rect;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefectKind {
    Unrouted,
    ComplexRoute,
    Crossing,
    Reverse,
    SharedPort,
    SplitMisaligned,
    Fan,
    Label,
    LabelPoor,
    /// A fan's shared label off the root of the fan's tree.
    FanLabelLeaf,
    Frame,
    ContainerEmpty,
    FlowGap,
    /// A relation runs up, down or diagonally instead of to the right. Only with `complete_defects`.
    Direction,
    /// A relation with one or two bends between nodes that could stand on one line. Only with `complete_defects`.
    Step,
    /// The arrow points against where its target stands. Only with `complete_defects`.
    Arrow,
    /// Length of a group's lines: a relation or a fan. Only with `complete_defects`.
    Length,
    /// A fan block stands lines away from the shared node: the extra trunk length. Only with `complete_defects`.
    FarFan,
    /// Room beyond the lower bound of the spec: area, rows, size, added rails. Only with `complete_defects`.
    ExcessSpace,
    /// Random move without a defect.
    Any,
}

impl DefectKind {
    pub fn name(self) -> &'static str {
        match self {
            DefectKind::Unrouted => "unrouted",
            DefectKind::ComplexRoute => "complexRoute",
            DefectKind::Crossing => "crossing",
            DefectKind::Reverse => "reverse",
            DefectKind::SharedPort => "sharedPort",
            DefectKind::SplitMisaligned => "splitMisaligned",
            DefectKind::Fan => "fan",
            DefectKind::Label => "label",
            DefectKind::LabelPoor => "labelPoor",
            DefectKind::FanLabelLeaf => "fanLabelLeaf",
            DefectKind::Frame => "frame",
            DefectKind::ContainerEmpty => "containerEmpty",
            DefectKind::FlowGap => "flowGap",
            DefectKind::Direction => "direction",
            DefectKind::Step => "step",
            DefectKind::Arrow => "arrow",
            DefectKind::Length => "length",
            DefectKind::FarFan => "farFan",
            DefectKind::ExcessSpace => "excessSpace",
            DefectKind::Any => "any",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Defect {
    pub kind: DefectKind,
    pub penalty: f64,
    pub nodes: Vec<usize>,
    pub edges: Vec<usize>,
    pub containers: Vec<usize>,
    pub fan: Option<usize>,
}

impl Defect {
    fn new(kind: DefectKind, penalty: f64, nodes: Vec<usize>, edges: Vec<usize>) -> Defect {
        Defect {
            kind,
            penalty,
            nodes,
            edges,
            containers: Vec::new(),
            fan: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Score {
    pub total: f64,
    /// Score terms in order of appearance.
    pub parts: Vec<(&'static str, f64)>,
    /// Defects, worst first.
    pub defects: Vec<Defect>,
    pub crossings: usize,
    /// With `complete_defects`: the part of the total no defect names — the lower bound of area, rows and size for
    /// the spec. Every other point of the total belongs to a defect.
    pub unattributed: f64,
}

impl Score {
    fn add(&mut self, part: &'static str, value: f64) {
        match self.parts.iter_mut().find(|(name, _)| *name == part) {
            Some((_, sum)) => *sum += value,
            None => self.parts.push((part, value)),
        }
    }

    /// Score as a string: total and terms from the largest.
    pub fn summary(&self) -> String {
        let mut parts: Vec<&(&str, f64)> = self
            .parts
            .iter()
            .filter(|(_, value)| *value != 0.0)
            .collect();
        parts.sort_by(|first, second| second.1.total_cmp(&first.1));
        let parts: Vec<String> = parts
            .iter()
            .map(|(name, value)| format!("{name} {}", value.round()))
            .collect();
        format!("{} = {}", self.total.round(), parts.join(" + "))
    }
}

/// Score without labels: all terms except `labels` and `labelMissing`, and the place to insert them.
pub struct RoutingScore {
    score: Score,
    labels_at: usize,
    label_defects_at: usize,
}

impl RoutingScore {
    /// Lower bound of the full score: the same sum without label terms. They are non-negative, and a running sum
    /// of non-negative floats never decreases, so the bound never exceeds the score.
    pub fn bound(&self) -> f64 {
        self.score.parts.iter().map(|(_, value)| value).sum()
    }
}

/// Full score: label terms and defects go into their place; total and defect order are as in
/// a full evaluation.
pub fn finish_score(
    routing: RoutingScore,
    graph: &DiagramGraph,
    labels: &LabelPlacement,
    settings: &ScoreSettings,
) -> Score {
    let costs = &settings.costs;
    let RoutingScore {
        mut score,
        labels_at,
        label_defects_at,
    } = routing;
    let mut label_score = Score::default();
    // Labels.
    label_score.add("labels", labels.penalty * costs.label);
    for missing in &labels.missing {
        label_score.add("labelMissing", costs.label_missing);
        let nodes = missing
            .edges
            .iter()
            .flat_map(|&edge| [graph.edges[edge].source, graph.edges[edge].target])
            .collect();
        label_score.defects.push(Defect::new(
            DefectKind::Label,
            costs.label_missing,
            nodes,
            missing.edges.clone(),
        ));
    }
    // With complete defects every label above the best penalty a label can have is a defect, and the best penalty
    // stays outside the defects; otherwise only a poor label is one.
    let complete = settings.complete_defects;
    for placed in &labels.placed {
        let penalty = if complete {
            (placed.penalty - labels.best) * costs.label
        } else {
            placed.penalty * costs.label
        };
        if if complete { penalty > 0.0 } else { placed.penalty > settings.label_bad_threshold } {
            let edge = &graph.edges[placed.edge];
            label_score.defects.push(Defect::new(
                DefectKind::LabelPoor,
                penalty,
                vec![edge.source, edge.target],
                vec![placed.edge],
            ));
        }
    }
    // A fan's shared label off the root: a fixed price, so a slightly longer root with the label on it wins.
    if costs.fan_label_leaf != 0.0 {
        for placed in labels.placed.iter().filter(|placed| placed.off_fan_root()) {
            let fan = placed.fan.expect("a shared label names its fan");
            label_score.add("fanLabelLeaf", costs.fan_label_leaf);
            label_score.defects.push(Defect {
                fan: Some(fan),
                ..Defect::new(
                    DefectKind::FanLabelLeaf,
                    costs.fan_label_leaf,
                    vec![graph.fans[fan].common_node],
                    graph.fans[fan].edges.clone(),
                )
            });
        }
    }
    if complete {
        score.unattributed += labels.placed.len() as f64 * labels.best * costs.label;
    }
    score.parts.splice(labels_at..labels_at, label_score.parts);
    score
        .defects
        .splice(label_defects_at..label_defects_at, label_score.defects);
    score.total = score.parts.iter().map(|(_, value)| value).sum();
    // A covered cell is its node: a defect names a tall node once, whatever cells of it are at fault.
    if graph.real_nodes < graph.nodes.len() {
        for defect in &mut score.defects {
            let mut owners: Vec<usize> = Vec::with_capacity(defect.nodes.len());
            for &node in &defect.nodes {
                let owner = graph.owner_of(node);
                if !owners.contains(&owner) {
                    owners.push(owner);
                }
            }
            defect.nodes = owners;
        }
    }
    score
        .defects
        .sort_by(|first, second| second.penalty.total_cmp(&first.penalty));
    score
}

/// Layout score before labels.
pub fn score_routing(
    graph: &DiagramGraph,
    genes: &Genes,
    grid: &RailGrid,
    router: &Router,
    settings: &ScoreSettings,
) -> RoutingScore {
    let costs = &settings.costs;
    let multiplier = |edge: usize| {
        graph.edge_multiplier(
            edge,
            settings.primary_multiplier,
            settings.secondary_multiplier,
        )
    };
    let mut score = Score::default();
    let (row, column) = (&genes.row, &genes.column);

    // Unrouted relations.
    for (index, edge) in graph.edges.iter().enumerate() {
        if router.routes[index].is_none() {
            score.add("unrouted", costs.unrouted);
            score.defects.push(Defect::new(
                DefectKind::Unrouted,
                costs.unrouted,
                vec![edge.source, edge.target],
                vec![index],
            ));
        }
    }

    // Length: a fan trunk counts once. A segment shared by several groups (lines of one port) counts once with the
    // largest importance factor, each further group adds shared_length with its factor. Group segments also serve
    // the fan trunk check.
    struct GroupSegments {
        segments: HashSet<usize>,
        multiplier: f64,
        total_length: usize,
    }
    let mut group_segments: HashMap<u32, GroupSegments> = HashMap::new();
    let mut group_order = Vec::new();
    for route in router.routes.iter().flatten() {
        let entry = group_segments.entry(route.group).or_insert_with(|| {
            group_order.push(route.group);
            GroupSegments {
                segments: HashSet::new(),
                multiplier: multiplier(route.edge),
                total_length: 0,
            }
        });
        for pair in route.crossings.windows(2) {
            let vertical = if pair[0].abs_diff(pair[1]) == 1 { 0 } else { 1 };
            entry.segments.insert(pair[0].min(pair[1]) * 2 + vertical);
        }
        entry.total_length += route.length;
    }
    // Ordered maps below: sums and defects must not depend on the hash order, or the search is not reproducible.
    let mut segment_multipliers: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for group in &group_order {
        let segments = &group_segments[group];
        for &segment in &segments.segments {
            segment_multipliers.entry(segment).or_default().push(segments.multiplier);
        }
    }
    let (mut length, mut shared_length) = (0.0, 0.0);
    for multipliers in segment_multipliers.values() {
        let largest = multipliers.iter().copied().fold(0.0, f64::max);
        length += largest;
        shared_length += multipliers.iter().sum::<f64>() - largest;
    }
    score.add("length", length * costs.length);
    if shared_length > 0.0 {
        score.add("sharedLength", shared_length * costs.shared_length);
    }
    // With complete defects each group owns its share of length and sharedLength: a segment's largest factor goes to
    // the first group in route order that has it, every other group on the segment pays its shared share.
    let complete = settings.complete_defects;
    let mut length_shares: Vec<(u32, f64)> = Vec::new();
    if complete {
        let mut owners: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
        for (position, group) in group_order.iter().enumerate() {
            let segments = &group_segments[group];
            for &segment in &segments.segments {
                owners.entry(segment).or_default().push((position, segments.multiplier));
            }
        }
        length_shares = group_order.iter().map(|&group| (group, 0.0)).collect();
        for groups in owners.values() {
            let largest = groups.iter().map(|&(_, factor)| factor).fold(0.0, f64::max);
            let owner = groups.iter().position(|&(_, factor)| factor == largest).expect("a segment has a group");
            for (index, &(position, factor)) in groups.iter().enumerate() {
                length_shares[position].1 += if index == owner {
                    factor * costs.length
                } else {
                    factor * costs.shared_length
                };
            }
        }
    }

    // Bends with growing cost; detour — the route is much longer than the straight distance.
    for route in router.routes.iter().flatten() {
        let edge = &graph.edges[route.edge];
        let mut penalty = 0.0;
        for bend in 1..=route.bends {
            penalty += costs.bend * (1.0 + (bend - 1) as f64 * settings.bend_progression);
        }
        if route.bends > settings.soft_bends {
            penalty += (route.bends - settings.soft_bends) as f64 * costs.too_many_bends;
        }
        penalty *= multiplier(route.edge);
        score.add("bends", penalty);
        let (start, end) = (
            route.points[0],
            *route.points.last().expect("route is not empty"),
        );
        let direct = (start.0 - end.0).abs() + (start.1 - end.1).abs();
        let detour = (route.length as f64 - direct as f64 - settings.detour_allowance).max(0.0);
        if detour > 0.0 {
            score.add("detour", detour * costs.detour * multiplier(route.edge));
        }
        if route.bends >= 3 || detour > 0.0 {
            // The detour term of the score carries the importance factor; complete defects carry it too.
            let detour_penalty = if complete {
                detour * costs.detour * multiplier(route.edge)
            } else {
                detour * costs.detour
            };
            score.defects.push(Defect::new(
                DefectKind::ComplexRoute,
                penalty + detour_penalty,
                vec![edge.source, edge.target],
                vec![route.edge],
            ));
        } else if complete && penalty > 0.0 {
            score.defects.push(Defect::new(
                DefectKind::Step,
                penalty,
                vec![edge.source, edge.target],
                vec![route.edge],
            ));
        }
    }

    // Extra frame crossings: a relation leaves a frame and comes back. Needed ones are frames that separate the ends.
    for route in router.routes.iter().flatten() {
        let edge = &graph.edges[route.edge];
        let source_chain: HashSet<usize> = graph.nodes[edge.source]
            .container_chain
            .iter()
            .copied()
            .collect();
        let target_chain: HashSet<usize> = graph.nodes[edge.target]
            .container_chain
            .iter()
            .copied()
            .collect();
        let needed = source_chain.symmetric_difference(&target_chain).count();
        let actual: usize = grid
            .frame_rects
            .iter()
            .map(|frame| frame_crossings(&route.points, frame))
            .sum();
        let extra = actual.saturating_sub(needed);
        if extra == 0 {
            continue;
        }
        let penalty = extra as f64 * costs.frame_crossing * multiplier(route.edge);
        score.add("frameCrossing", penalty);
        score.defects.push(Defect::new(
            DefectKind::ComplexRoute,
            penalty,
            vec![edge.source, edge.target],
            vec![route.edge],
        ));
    }

    // Junctions: lines meet at a crossing from all four sides, one of them turns there, and they come from two or more
    // nodes and go to two or more nodes — a fork and a merge in one point read as a crossroads.
    {
        let width = grid.width;
        let mut sides: BTreeMap<usize, ([bool; 4], bool, Vec<usize>)> = BTreeMap::new();
        for route in router.routes.iter().flatten() {
            let crossings = &route.crossings;
            for index in 0..crossings.len() {
                let point = crossings[index];
                let entry = sides.entry(point).or_insert(([false; 4], false, Vec::new()));
                let mut mark = |other: usize| {
                    let side = if other + 1 == point {
                        2
                    } else if other == point + 1 {
                        0
                    } else if other + width == point {
                        3
                    } else {
                        1
                    };
                    entry.0[side] = true;
                };
                if index > 0 {
                    mark(crossings[index - 1]);
                }
                if index + 1 < crossings.len() {
                    mark(crossings[index + 1]);
                }
                if index > 0
                    && index + 1 < crossings.len()
                    && (crossings[index - 1].abs_diff(point) == 1) != (crossings[index + 1].abs_diff(point) == 1)
                {
                    entry.1 = true;
                }
                if !entry.2.contains(&route.edge) {
                    entry.2.push(route.edge);
                }
            }
        }
        for (all_sides, turned, edges) in sides.into_values() {
            if !turned || !all_sides.iter().all(|&side| side) {
                continue;
            }
            // A fork of lines from one node or a merge into one node reads well: a junction needs two of each.
            let sources: HashSet<usize> = edges.iter().map(|&edge| graph.edges[edge].source).collect();
            let targets: HashSet<usize> = edges.iter().map(|&edge| graph.edges[edge].target).collect();
            let one_node = sources.len() < 2 || targets.len() < 2;
            let groups: HashSet<u32> = edges.iter().map(|&edge| graph.edges[edge].group).collect();
            // With junction_of_one_node only the lines of one group — a fan on its spine — are spared.
            if if settings.junction_of_one_node { groups.len() < 2 } else { one_node } {
                continue;
            }
            let penalty = costs.junction
                * edges
                    .iter()
                    .map(|&edge| multiplier(edge))
                    .fold(0.0, f64::max);
            if penalty <= 0.0 {
                continue;
            }
            score.add("junction", penalty);
            score.defects.push(Defect::new(DefectKind::Crossing, penalty, Vec::new(), edges));
        }
    }

    // Crossings: foreign groups horizontally and vertically at one crossing.
    let mut edges_of_group: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, edge) in graph.edges.iter().enumerate() {
        edges_of_group.entry(edge.group).or_default().push(index);
    }
    let group_multiplier = |group: u32| {
        edges_of_group[&group]
            .iter()
            .map(|&edge| multiplier(edge))
            .fold(f64::MIN, f64::max)
    };
    for crossing in 0..grid.crossing_count() {
        let (horizontal, vertical) = router.straight_groups_at(crossing);
        if horizontal == 0 || vertical == 0 || horizontal == vertical {
            continue;
        }
        score.crossings += 1;
        let penalty =
            costs.crossing * group_multiplier(horizontal).max(group_multiplier(vertical));
        score.add("crossings", penalty);
        let mut edges = edges_of_group[&horizontal].clone();
        edges.extend(&edges_of_group[&vertical]);
        score.defects.push(Defect::new(
            DefectKind::Crossing,
            penalty,
            Vec::new(),
            edges,
        ));
    }

    // Parallel lines: a corridor between two columns or two rows with lines on more than one rail side by side.
    // Lines of one trunk lie on one rail and count once. In every cell along the corridor each rail beyond the
    // first costs corridor_rails: lines side by side along the whole corridor pay more than over one cell.
    if costs.corridor_rails > 0.0 {
        for vertical in [true, false] {
            // Bands of the node columns (rows): a line between two bands runs in a corridor.
            // A tall node gives the band of every row it covers: the corridors between them stay corridors.
            let mut bands: Vec<(f64, f64)> = grid
                .node_boxes
                .iter()
                .flat_map(|node| {
                    let (first, last) = match vertical {
                        true => (0, 0),
                        false => (grid.row_of(node.y0 as i32), grid.row_of(node.y1 as i32)),
                    };
                    (first..=last).map(move |covered| match (vertical, first == last) {
                        (true, _) => (node.x0, node.x1),
                        (false, true) => (node.y0, node.y1),
                        (false, false) => {
                            let top = grid.row_starts[covered] as f64;
                            (top, top + node.y1 - grid.row_starts[last] as f64)
                        }
                    })
                })
                .collect();
            bands.sort_by(|a, b| a.0.total_cmp(&b.0));
            bands.dedup();
            // Corridor index → rail → (spans along the corridor, relations).
            let mut corridors: BTreeMap<usize, BTreeMap<i32, (Vec<(i32, i32)>, Vec<usize>)>> = BTreeMap::new();
            for route in router.routes.iter().flatten() {
                for pair in route.points.windows(2) {
                    let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                    let (rail, from, to) = if vertical && x0 == x1 && y0 != y1 {
                        (x0, y0.min(y1), y0.max(y1))
                    } else if !vertical && y0 == y1 && x0 != x1 {
                        (y0, x0.min(x1), x0.max(x1))
                    } else {
                        continue;
                    };
                    let at = rail as f64;
                    if bands.iter().any(|&(low, high)| low <= at && at <= high) {
                        continue;
                    }
                    let corridor = bands.iter().filter(|&&(_, high)| high < at).count();
                    let entry = corridors.entry(corridor).or_default().entry(rail).or_default();
                    entry.0.push((from, to));
                    if !entry.1.contains(&route.edge) {
                        entry.1.push(route.edge);
                    }
                }
            }
            // Cells along the corridor: a row (a column) with the gap after it; the margins join the outer cells.
            let starts = if vertical { &grid.row_starts } else { &grid.column_starts };
            let end = if vertical { grid.height } else { grid.width } as i32;
            let mut bounds: Vec<i32> = vec![0];
            bounds.extend(starts.iter().skip(1).copied());
            bounds.push(end);
            for rails in corridors.values() {
                // In each cell: the most rails occupied side by side; every rail beyond the first is paid.
                let mut extra = 0;
                for cell in bounds.windows(2) {
                    let mut events: Vec<(i32, i32)> = Vec::new();
                    for (spans, _) in rails.values() {
                        let mut clipped: Vec<(i32, i32)> = spans
                            .iter()
                            .map(|&(from, to)| (from.max(cell[0]), to.min(cell[1])))
                            .filter(|&(from, to)| from < to)
                            .collect();
                        clipped.sort_unstable();
                        let mut merged: Vec<(i32, i32)> = Vec::new();
                        for (from, to) in clipped {
                            match merged.last_mut() {
                                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                                _ => merged.push((from, to)),
                            }
                        }
                        for (from, to) in merged {
                            events.push((from, 1));
                            events.push((to, -1));
                        }
                    }
                    events.sort_unstable();
                    let (mut now, mut widest) = (0, 0);
                    for (_, change) in events {
                        now += change;
                        widest = widest.max(now);
                    }
                    extra += (widest - 1).max(0);
                }
                if extra > 0 {
                    let penalty = extra as f64 * costs.corridor_rails;
                    score.add("parallel", penalty);
                    let mut edges: Vec<usize> = rails.values().flat_map(|(_, edges)| edges.iter().copied()).collect();
                    edges.sort_unstable();
                    edges.dedup();
                    score.defects.push(Defect::new(DefectKind::Crossing, penalty, Vec::new(), edges));
                }
            }
        }
    }

    // Flow direction: main relations left to right; without main ones — all, with a smaller weight.
    let flow_all = !graph.has_primary_edges;
    for (index, edge) in graph.edges.iter().enumerate() {
        let factor = if edge.primary {
            1.0
        } else if flow_all {
            settings.secondary_flow_factor
        } else {
            settings.secondary_flow_factor * 0.5
        };
        let cycle_factor = if graph.edge_inside_cycle(index) {
            settings.scc_direction_factor
        } else {
            1.0
        };
        let column_delta = column[edge.target] - column[edge.source];
        // Above and below are read by the rows the nodes cover: nodes stand level when the middle row of one lies
        // among the rows of the other, so a node beside any row of a tall one is level with it.
        let row_delta = graph.rows_apart(row, edge.source, edge.target);
        // Blocks follow the flow to the right, then down. A target to the left costs reverse; above in the same column —
        // upward; right and above — rising. A main relation also pays same_column for a target below in the same column
        // and falling for a target right and below: straight to the right reads best. A secondary relation going down
        // is natural and free.
        // A secondary relation going up pays the upward costs times secondary_against_flow on top of its factor.
        let against = if edge.primary {
            1.0
        } else {
            settings.secondary_against_flow
        };
        let penalty = cycle_factor
            * factor
            * if column_delta < 0 {
                costs.reverse
            } else if column_delta == 0 && row_delta < 0 {
                costs.upward * against
            } else if column_delta == 0 && row_delta > 0 && edge.primary {
                costs.same_column
            } else if column_delta > 0 && row_delta < 0 {
                costs.rising * against
            } else if column_delta > 0 && row_delta > 0 && edge.primary {
                costs.falling
            } else {
                0.0
            };
        if penalty > 0.0 {
            score.add("direction", penalty);
            if column_delta < 0 || complete {
                score.defects.push(Defect::new(
                    if column_delta < 0 { DefectKind::Reverse } else { DefectKind::Direction },
                    penalty,
                    vec![edge.source, edge.target],
                    vec![index],
                ));
            }
        }
        // An arrow looks best pointing right, then down; left and up are worse. The penalty uses the last
        // route segment, times the importance factor for a main relation. Without a route — by nodes.
        let (arrow_x, arrow_y) = match &router.routes[index] {
            Some(route) => {
                let last = route.points[route.points.len() - 1];
                let before = route.points[route.points.len() - 2];
                (last.0 - before.0, last.1 - before.1)
            }
            None => (column_delta, row_delta),
        };
        // The arrow costs only when it disagrees with where the target stands: a target to the right expects an arrow to
        // the right, below — down, right and below — either. A target left or above already pays the direction costs
        // for going there, so its arrow pointing there is free; entering it from the far side still costs.
        let expected = (arrow_x > 0 && column_delta > 0)
            || (arrow_y > 0 && row_delta > 0)
            || (arrow_x < 0 && column_delta < 0)
            || (arrow_y < 0 && row_delta < 0);
        let arrow = if expected {
            0.0
        } else {
            (if arrow_x < 0 { costs.arrow_left } else { 0.0 })
                + (if arrow_y < 0 { costs.arrow_up } else { 0.0 })
                + (if arrow_y > 0 { costs.arrow_down } else { 0.0 })
        };
        if arrow > 0.0 {
            score.add("arrow", arrow * multiplier(index));
            if complete {
                score.defects.push(Defect::new(
                    DefectKind::Arrow,
                    arrow * multiplier(index),
                    vec![edge.target],
                    vec![index],
                ));
            }
        }
    }

    // Shared ports: each extra group at a port. Entry and exit at one point cost mixed_port; several exits or
    // entries cost shared_port, or parallel_shared_port for a group joining the same pair of nodes as an earlier one.
    for (port, uses) in router.port_uses.iter().enumerate() {
        let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
        for port_use in uses {
            match groups.iter_mut().find(|(group, _)| *group == port_use.group) {
                Some((_, edges)) => edges.push(port_use.edge),
                None => groups.push((port_use.group, vec![port_use.edge])),
            }
        }
        if groups.len() < 2 {
            continue;
        }
        let mixed = uses.iter().any(|port_use| port_use.outgoing)
            && uses.iter().any(|port_use| !port_use.outgoing);
        let penalty = if mixed {
            let penalty = costs.mixed_port * (groups.len() - 1) as f64;
            score.add("mixedPort", penalty);
            penalty
        } else {
            let (mut shared, mut parallel) = (0.0, 0.0);
            for index in 1..groups.len() {
                let joins_earlier = groups[..index].iter().any(|(_, earlier)| {
                    earlier.iter().any(|&first| {
                        groups[index].1.iter().any(|&second| graph.same_node_pair(first, second))
                    })
                });
                if joins_earlier {
                    parallel += costs.parallel_shared_port;
                } else {
                    shared += costs.shared_port;
                }
            }
            if shared > 0.0 {
                score.add("sharedPort", shared);
            }
            if parallel > 0.0 {
                score.add("parallelSharedPort", parallel);
            }
            shared + parallel
        };
        if penalty <= 0.0 {
            continue;
        }
        score.defects.push(Defect::new(
            DefectKind::SharedPort,
            penalty,
            vec![grid.ports[port].node],
            uses.iter().map(|port_use| port_use.edge).collect(),
        ));
    }

    // Fork on neighbouring rails: relations of one port turn off a shared segment in one cell but not at one point.
    for (first, second) in router.misaligned_splits() {
        score.add("splitMisaligned", costs.split_misaligned);
        score.defects.push(Defect::new(
            DefectKind::SplitMisaligned,
            costs.split_misaligned,
            Vec::new(),
            vec![first, second],
        ));
    }

    // Split fans: allowed, but penalised.
    for &fan in &genes.split_fans {
        score.add("fanSplit", costs.fan_split);
        let mut nodes = vec![graph.fans[fan].common_node];
        nodes.extend(&graph.fans[fan].members);
        score.defects.push(Defect {
            fan: Some(fan),
            ..Defect::new(
                DefectKind::Fan,
                costs.fan_split,
                nodes,
                graph.fans[fan].edges.clone(),
            )
        });
    }

    // Fans: members side by side in one column or row, a shared trunk, the shared node opposite, one target side.
    for (fan_index, fan) in graph.fans.iter().enumerate() {
        let rows: Vec<i32> = fan.members.iter().map(|&member| row[member]).collect();
        let columns: Vec<i32> = fan.members.iter().map(|&member| column[member]).collect();
        let row_span = rows.iter().max().unwrap() - rows.iter().min().unwrap();
        let column_span = columns.iter().max().unwrap() - columns.iter().min().unwrap();
        let misalignment = row_span.min(column_span);
        // Down a column a member fills every row it covers: the cells under a tall member are not holes.
        let last_row = |node: usize| row[node] + graph.span_of(node) - 1;
        let holes = if row_span > column_span {
            let bottom = fan.members.iter().map(|&member| last_row(member)).max().unwrap();
            let cells: i32 = fan.members.iter().map(|&member| graph.span_of(member)).sum();
            bottom - rows.iter().min().unwrap() + 1 - cells
        } else {
            column_span + 1 - fan.members.len() as i32
        }
        .max(0);
        let mut penalty = misalignment as f64 * costs.fan_spread + holes as f64 * costs.fan_gap;
        if let Some(segments) = router.routes[fan.edges[0]]
            .as_ref()
            .and_then(|route| group_segments.get(&route.group))
            && segments.segments.len() as f64
                >= segments.total_length as f64 * settings.fan_trunk_ratio
        {
            penalty += costs.fan_no_trunk;
        }
        if penalty > 0.0 {
            score.add("fan", penalty);
        }
        // Comb: members in a line, but the shared node stands along the line rather than opposite it.
        if misalignment == 0 && fan.members.len() >= 2 {
            let axis = if row_span == 0 { column } else { row };
            // Down a column the line of the members and the shared node run to the last rows they cover.
            let end = |node: usize| if row_span == 0 { column[node] } else { last_row(node) } as f64;
            let low = fan.members.iter().map(|&member| axis[member]).min().unwrap() as f64;
            let high = fan.members.iter().map(|&member| end(member)).fold(f64::MIN, f64::max);
            let (common, common_end) = (axis[fan.common_node] as f64, end(fan.common_node));
            let outside = (low - common_end).max(common - high).max(0.0);
            let offset = ((common + common_end) / 2.0 - (low + high) / 2.0).abs();
            let comb = outside * costs.fan_comb + offset * costs.fan_center;
            if comb > 0.0 {
                score.add("fanComb", comb);
                penalty += comb;
            }
        }
        // Target sides: all lines enter the targets (or leave the sources) from one side.
        let sides: Vec<usize> = fan
            .edges
            .iter()
            .filter_map(|&edge| router.routes[edge].as_ref())
            .map(|route| {
                if fan.direction == FanDirection::Outgoing {
                    route.target_side
                } else {
                    route.source_side
                }
            })
            .collect();
        if sides.len() >= 2 {
            let facing = fan_facing_side(graph, fan, row, column);
            let odd = match facing {
                Some(facing) => sides.iter().filter(|&&side| side != facing).count(),
                None => {
                    let most_common = (0..4)
                        .map(|side| sides.iter().filter(|&&value| value == side).count())
                        .max()
                        .unwrap_or(0);
                    sides.len() - most_common
                }
            };
            if odd > 0 {
                score.add("fanSides", odd as f64 * costs.fan_sides);
                penalty += odd as f64 * costs.fan_sides;
            }
        }
        if penalty > 0.0 {
            let mut nodes = vec![fan.common_node];
            nodes.extend(&fan.members);
            score.defects.push(Defect {
                fan: Some(fan_index),
                ..Defect::new(DefectKind::Fan, penalty, nodes, fan.edges.clone())
            });
        }
        // Far block: members in a line across the axis from the shared node, but not in the next line. The rails of
        // the lines between are trunk length the block would not need next to the shared node.
        if complete
            && misalignment == 0
            && fan.members.len() >= 2
            && !genes.split_fans.contains(&fan_index)
            && let Some(route) = router.routes[fan.edges[0]].as_ref()
            && let Some(share) = length_shares.iter_mut().find(|(group, _)| *group == route.group)
        {
            // Rows are counted between the nearest rows of the members and of the shared node: the next line after a
            // tall shared node is the one under its last row.
            let (starts, line, common) = if column_span == 0 {
                (&grid.column_starts, columns[0], column[fan.common_node])
            } else {
                let (top, bottom) = (row[fan.common_node], last_row(fan.common_node));
                let nearest = fan.members.iter().map(|&member| last_row(member)).max().unwrap();
                if rows[0] > bottom {
                    (&grid.row_starts, rows[0], bottom)
                } else if nearest < top {
                    (&grid.row_starts, nearest, top)
                } else {
                    (&grid.row_starts, top, top)
                }
            };
            let next = common + (line - common).signum();
            let excess_rails = match (starts.get(line as usize), starts.get(next as usize)) {
                (Some(&at), Some(&near)) if line != common && line != next => (at - near).abs() as f64,
                _ => 0.0,
            };
            let far = (excess_rails * multiplier(fan.edges[0]) * costs.length).min(share.1);
            if far > 0.0 {
                share.1 -= far;
                let mut nodes = vec![fan.common_node];
                nodes.extend(&fan.members);
                score.defects.push(Defect {
                    fan: Some(fan_index),
                    ..Defect::new(DefectKind::FarFan, far, nodes, fan.edges.clone())
                });
            }
        }
    }
    // Length of each group: its relations and their ends.
    if complete {
        let mut group_edges: HashMap<u32, Vec<usize>> = HashMap::new();
        for route in router.routes.iter().flatten() {
            group_edges.entry(route.group).or_default().push(route.edge);
        }
        for &(group, share) in &length_shares {
            if share <= 0.0 {
                continue;
            }
            let edges = group_edges.remove(&group).unwrap_or_default();
            let mut nodes: Vec<usize> = Vec::new();
            for &edge in &edges {
                for node in [graph.edges[edge].source, graph.edges[edge].target] {
                    if !nodes.contains(&node) {
                        nodes.push(node);
                    }
                }
            }
            score.defects.push(Defect::new(DefectKind::Length, share, nodes, edges));
        }
    }

    // Labels — finish_score inserts them; the place is remembered.
    let labels_at = score.parts.len();
    let label_defects_at = score.defects.len();

    // Frames: close parallel sides of different frames. A merged bottom of nested frames is cheaper than other contacts.
    let frames = &grid.frame_rects;
    for first in 0..frames.len() {
        for second in first + 1..frames.len() {
            let mut touches =
                frame_touches(&frames[first], &frames[second], settings.frame_min_gap);
            if touches == 0 {
                continue;
            }
            let (a, b) = (frames[first].container, frames[second].container);
            let nested = graph.container_contains(a, b) || graph.container_contains(b, a);
            let mut penalty = 0.0;
            if nested && (frames[first].y1 - frames[second].y1).abs() < settings.frame_min_gap {
                touches -= 1;
                penalty += costs.frame_bottom_shared;
            }
            penalty += touches as f64 * costs.frame_collision;
            score.add("frames", penalty);
            score.defects.push(Defect {
                containers: vec![first, second],
                ..Defect::new(DefectKind::Frame, penalty, Vec::new(), Vec::new())
            });
        }
    }
    // Empty cells inside a frame.
    for (index, container) in graph.containers.iter().enumerate() {
        let rect = container_cell_rect(graph, index, row, column);
        let area =
            (rect.last_row - rect.first_row + 1) * (rect.last_column - rect.first_column + 1);
        let empty = area - container.all_nodes.len() as i32;
        if empty > 0 {
            let penalty = empty as f64 * costs.container_empty;
            score.add("containerEmpty", penalty);
            score.defects.push(Defect {
                containers: vec![index],
                ..Defect::new(
                    DefectKind::ContainerEmpty,
                    penalty,
                    container.all_nodes.clone(),
                    Vec::new(),
                )
            });
        }
    }

    // Sparse lines: empty cells of a column or a row that holds no node of a main relation, no flow item and no
    // node of a fan. Cells inside frames belong to containerEmpty.
    if costs.sparse_line > 0.0 {
        let mut anchored = vec![false; graph.nodes.len()];
        for edge in graph.edges.iter().filter(|edge| edge.primary) {
            anchored[edge.source] = true;
            anchored[edge.target] = true;
        }
        for fan in &graph.fans {
            anchored[fan.common_node] = true;
            // The ends of a fan stand in a line of their own by right, like its shared node.
            if settings.sparse_line_fan_ends {
                for &member in &fan.members {
                    anchored[member] = true;
                }
            }
        }
        for flow in &graph.flows {
            for &item in &flow.items {
                for node in crate::flows::item_nodes(graph, item) {
                    anchored[node] = true;
                }
            }
        }
        // A cell a tall node covers is a cell of that node: a line it anchors is anchored along its whole height.
        for node in 0..graph.real_nodes {
            for cell in graph.covered_cells(node) {
                anchored[cell] = anchored[node];
            }
        }
        let rects: Vec<_> = (0..graph.containers.len())
            .map(|index| container_cell_rect(graph, index, row, column))
            .collect();
        let (first_row, last_row) = (*row.iter().min().unwrap(), *row.iter().max().unwrap());
        let (first_column, last_column) = (*column.iter().min().unwrap(), *column.iter().max().unwrap());
        let taken = |at_row: i32, at_column: i32| {
            (0..graph.nodes.len()).any(|node| row[node] == at_row && column[node] == at_column)
                || rects.iter().any(|rect| {
                    rect.first_row <= at_row
                        && at_row <= rect.last_row
                        && rect.first_column <= at_column
                        && at_column <= rect.last_column
                })
        };
        let lines = (first_column..=last_column)
            .map(|line| (true, line))
            .chain((first_row..=last_row).map(|line| (false, line)));
        for (vertical, line) in lines {
            let nodes: Vec<usize> = (0..graph.nodes.len())
                .filter(|&node| if vertical { column[node] == line } else { row[node] == line })
                .collect();
            if nodes.is_empty() || nodes.iter().any(|&node| anchored[node]) {
                continue;
            }
            let empty = if vertical {
                (first_row..=last_row).filter(|&at| !taken(at, line)).count()
            } else {
                (first_column..=last_column).filter(|&at| !taken(line, at)).count()
            };
            let paid = empty as f64 - costs.sparse_line_free;
            if paid > 0.0 {
                let penalty = paid * costs.sparse_line;
                score.add("sparseLine", penalty);
                score
                    .defects
                    .push(Defect::new(DefectKind::ContainerEmpty, penalty, nodes, Vec::new()));
            }
        }
    }

    // Sibling containers (one parent or both top level). Alignment by pairs: one above the other should share left
    // and right borders, side by side — top and bottom ones; frame_align for each border off the line. Any two siblings
    // should be of one size: frame_size per cell of width and height difference.
    let align_pairs = settings.frame_align_by == FrameAlignBy::Pairs;
    for first in 0..frames.len() {
        for second in first + 1..frames.len() {
            let (a, b) = (frames[first].container, frames[second].container);
            if graph.containers[a].parent != graph.containers[b].parent {
                continue;
            }
            let (fa, fb) = (&frames[first], &frames[second]);
            let x_overlap = fa.x1.min(fb.x1) - fa.x0.max(fb.x0);
            let y_overlap = fa.y1.min(fb.y1) - fa.y0.max(fb.y0);
            let off = |p: f64, q: f64| ((p - q).abs() > 0.5) as i32;
            let misaligned = if !align_pairs {
                0
            } else if x_overlap > 0.0 && y_overlap <= 0.0 {
                off(fa.x0, fb.x0) + off(fa.x1, fb.x1)
            } else if y_overlap > 0.0 && x_overlap <= 0.0 {
                off(fa.y0, fb.y0) + off(fa.y1, fb.y1)
            } else {
                0
            };
            let (ra, rb) = (
                container_cell_rect(graph, a, row, column),
                container_cell_rect(graph, b, row, column),
            );
            let size_difference = ((ra.last_column - ra.first_column) - (rb.last_column - rb.first_column)).abs()
                + ((ra.last_row - ra.first_row) - (rb.last_row - rb.first_row)).abs();
            let mut penalty = 0.0;
            if misaligned > 0 {
                let align = misaligned as f64 * costs.frame_align;
                score.add("frameAlign", align);
                penalty += align;
            }
            if size_difference > 0 {
                let size = size_difference as f64 * costs.frame_size;
                score.add("frameSize", size);
                penalty += size;
            }
            if penalty > 0.0 {
                score.defects.push(Defect {
                    containers: vec![a, b],
                    ..Defect::new(
                        DefectKind::Frame,
                        penalty,
                        graph.containers[a]
                            .all_nodes
                            .iter()
                            .chain(&graph.containers[b].all_nodes)
                            .copied()
                            .collect(),
                        Vec::new(),
                    )
                });
            }
        }
    }

    // Alignment by borders: a frame should stand in one column or in one row with some sibling — share with it the
    // left and the right border, or the top and the bottom one — wherever the sibling stands. The frame pays
    // frame_align for each border short of the two, counted against the sibling it is aligned with best: nothing for
    // two shared borders, one frame_align for one, two for none. Moving a frame aside without putting it on the lines
    // of a sibling changes nothing.
    // Alignment by each border: a border is on a line when the same border of some sibling lies on it, wherever the
    // sibling stands. The frame pays frame_align for each of its four borders that is on no such line. Two frames of
    // one extent side by side or one above the other share two borders; a size that shares no border earns nothing.
    if settings.frame_align_by == FrameAlignBy::Each {
        let on_line = |p: f64, q: f64| (p - q).abs() <= 0.5;
        for frame in frames.iter() {
            let parent = graph.containers[frame.container].parent;
            let siblings: Vec<&_> = frames
                .iter()
                .filter(|other| {
                    other.container != frame.container && graph.containers[other.container].parent == parent
                })
                .collect();
            // A frame without siblings has nothing to align with.
            if siblings.is_empty() {
                continue;
            }
            let off = [
                siblings.iter().all(|other| !on_line(frame.x0, other.x0)),
                siblings.iter().all(|other| !on_line(frame.x1, other.x1)),
                siblings.iter().all(|other| !on_line(frame.y0, other.y0)),
                siblings.iter().all(|other| !on_line(frame.y1, other.y1)),
            ]
            .iter()
            .filter(|&&off| off)
            .count();
            if off == 0 {
                continue;
            }
            let penalty = off as f64 * costs.frame_align;
            score.add("frameAlign", penalty);
            score.defects.push(Defect {
                containers: vec![frame.container],
                ..Defect::new(
                    DefectKind::Frame,
                    penalty,
                    graph.containers[frame.container].all_nodes.clone(),
                    Vec::new(),
                )
            });
        }
    }
    if settings.frame_align_by == FrameAlignBy::Borders {
        let on_line = |p: f64, q: f64| ((p - q).abs() <= 0.5) as usize;
        for frame in frames.iter() {
            let parent = graph.containers[frame.container].parent;
            let shared = frames
                .iter()
                .filter(|other| {
                    other.container != frame.container && graph.containers[other.container].parent == parent
                })
                .map(|other| {
                    (on_line(frame.x0, other.x0) + on_line(frame.x1, other.x1))
                        .max(on_line(frame.y0, other.y0) + on_line(frame.y1, other.y1))
                })
                .max();
            // A frame without siblings has nothing to align with.
            let Some(shared) = shared else { continue };
            if shared == 2 {
                continue;
            }
            let penalty = (2 - shared) as f64 * costs.frame_align;
            score.add("frameAlign", penalty);
            score.defects.push(Defect {
                containers: vec![frame.container],
                ..Defect::new(
                    DefectKind::Frame,
                    penalty,
                    graph.containers[frame.container].all_nodes.clone(),
                    Vec::new(),
                )
            });
        }
    }

    // Flow containers off one line: neighbours side by side start on one row, one below the other — on one column.
    if costs.flow_line > 0.0 {
        for (first, second) in crate::flows::line_mismatches(graph, genes) {
            score.add("flowLine", costs.flow_line);
            score.defects.push(Defect {
                containers: vec![first, second],
                ..Defect::new(
                    DefectKind::Frame,
                    costs.flow_line,
                    graph.containers[first]
                        .all_nodes
                        .iter()
                        .chain(&graph.containers[second].all_nodes)
                        .copied()
                        .collect(),
                    Vec::new(),
                )
            });
        }
    }

    // Flow containers of different size: left to right — height, top to bottom — width, otherwise both.
    for (first, second, difference) in crate::flows::size_mismatches(graph, genes) {
        let penalty = difference as f64 * costs.flow_size;
        score.add("flowSize", penalty);
        score.defects.push(Defect {
            containers: vec![first, second],
            ..Defect::new(
                DefectKind::Frame,
                penalty,
                graph.containers[first]
                    .all_nodes
                    .iter()
                    .chain(&graph.containers[second].all_nodes)
                    .copied()
                    .collect(),
                Vec::new(),
            )
        });
    }

    // Gap between neighbouring flow items: empty cells along the axis and offset across it, gap squared.
    for (flow, first, second, gap) in crate::flows::gaps(graph, genes) {
        let penalty = (gap * gap) as f64 * costs.flow_gap;
        score.add("flowGap", penalty);
        let items = [
            graph.flows[flow].items[first],
            graph.flows[flow].items[second],
        ];
        score.defects.push(Defect {
            containers: items
                .iter()
                .filter_map(|item| match *item {
                    crate::flows::FlowItem::Container(container) => Some(container),
                    crate::flows::FlowItem::Node(_) => None,
                })
                .collect(),
            ..Defect::new(
                DefectKind::FlowGap,
                penalty,
                items
                    .iter()
                    .flat_map(|&item| crate::flows::item_nodes(graph, item))
                    .collect(),
                Vec::new(),
            )
        });
    }

    // Size: occupied area in rails, number of columns and rows, added room.
    let extent = used_extent(
        grid,
        router
            .routes
            .iter()
            .flatten()
            .map(|route| route.points.as_slice()),
    );
    let area = extent.width * extent.height * costs.area;
    score.add("area", area);
    let columns_used = column.iter().max().unwrap() - column.iter().min().unwrap() + 1;
    let rows_used = row.iter().max().unwrap() - row.iter().min().unwrap() + 1;
    // Every row costs per_row: a compact layout beats a tall one that only straightens a few arrows.
    if costs.per_row > 0.0 {
        score.add("rows", rows_used as f64 * costs.per_row);
    }
    let size_penalty = progressive_size_penalty(columns_used as f64, &costs.columns)
        + progressive_size_penalty(rows_used as f64, &costs.rows);
    if size_penalty > 0.0 {
        score.add("size", size_penalty);
        if !complete {
            score.defects.push(Defect::new(
                DefectKind::ContainerEmpty,
                size_penalty,
                (0..graph.real_nodes).collect(),
                Vec::new(),
            ));
        }
    }
    let added_rails = genes.total_extra_rails();
    let expansion = added_rails as f64 * costs.expansion;
    if added_rails > 0 {
        score.add("expansion", expansion);
    }
    // Excess space: area, rows and size above the lower bound of the spec, and added rails. The bound stays outside
    // the defects.
    if complete {
        let area_bound: f64 = grid
            .node_boxes
            .iter()
            .map(|node_box| (node_box.x1 - node_box.x0) * (node_box.y1 - node_box.y0))
            .sum::<f64>()
            * costs.area;
        let rows_part = if costs.per_row > 0.0 { rows_used as f64 * costs.per_row } else { 0.0 };
        // The bound counts cells: a tall node takes a cell in every row it covers.
        let lines_bound = lines_lower_bound(graph.nodes.len(), costs);
        score.unattributed = area_bound + lines_bound;
        let penalty = (area - area_bound) + (rows_part + size_penalty - lines_bound) + expansion;
        if penalty > 0.0 {
            let (last_row, last_column) = (*row.iter().max().unwrap(), *column.iter().max().unwrap());
            let (first_row, first_column) = (*row.iter().min().unwrap(), *column.iter().min().unwrap());
            let nodes = (0..graph.real_nodes)
                .filter(|&node| {
                    row[node] == first_row
                        || row[node] + graph.span_of(node) - 1 == last_row
                        || column[node] == first_column
                        || column[node] == last_column
                })
                .collect();
            score.defects.push(Defect::new(DefectKind::ExcessSpace, penalty, nodes, Vec::new()));
        }
    }

    RoutingScore {
        score,
        labels_at,
        label_defects_at,
    }
}

/// Lower bound of the rows and size terms for a spec of `nodes` nodes: the cheapest number of rows r with at least
/// ceil(nodes / r) columns. No layout pays less for rows and size together.
pub fn lines_lower_bound(nodes: usize, costs: &crate::settings::ScoreCosts) -> f64 {
    (1..=nodes.max(1))
        .map(|rows| {
            let columns = nodes.div_ceil(rows).max(1);
            let per_row = if costs.per_row > 0.0 { rows as f64 * costs.per_row } else { 0.0 };
            per_row
                + progressive_size_penalty(columns as f64, &costs.columns)
                + progressive_size_penalty(rows as f64, &costs.rows)
        })
        .fold(f64::INFINITY, f64::min)
}

/// Within comfortable limits size is free; beyond them the penalty grows quadratically.
fn progressive_size_penalty(count: f64, penalty: &SizeCosts) -> f64 {
    let soft = (count - penalty.comfort)
        .max(0.0)
        .min(penalty.limit - penalty.comfort);
    let hard = (count - penalty.limit).max(0.0);
    penalty.soft * soft * soft + penalty.hard * hard * hard
}

/// Fan member side facing the shared node: members in a column right of the shared node — left (2),
/// left of it — right (0); in a row below — top (3), above — bottom (1). Not in a line or not opposite — none.
/// A row of members beside the rows a tall shared node covers is not opposite it.
pub fn fan_facing_side(graph: &DiagramGraph, fan: &Fan, row: &[i32], column: &[i32]) -> Option<usize> {
    let rows: Vec<i32> = fan.members.iter().map(|&member| row[member]).collect();
    let columns: Vec<i32> = fan.members.iter().map(|&member| column[member]).collect();
    let common = fan.common_node;
    if columns.iter().all(|&value| value == columns[0]) && columns[0] != column[common] {
        return Some(if columns[0] > column[common] { 2 } else { 0 });
    }
    let below = graph.rows_apart(row, common, fan.members[0]);
    if rows.iter().all(|&value| value == rows[0]) && below != 0 {
        return Some(if below > 0 { 3 } else { 1 });
    }
    None
}

/// How many times a polyline crosses a frame border.
fn frame_crossings(points: &[(i32, i32)], frame: &FrameRect) -> usize {
    let mut count = 0;
    for pair in points.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let (ax, ay, bx, by) = (ax as f64, ay as f64, bx as f64, by as f64);
        if ax == bx {
            if ax <= frame.x0 || ax >= frame.x1 {
                continue;
            }
            let (low, high) = (ay.min(by), ay.max(by));
            count += [frame.y0, frame.y1]
                .iter()
                .filter(|&&y| y > low && y < high)
                .count();
        } else {
            if ay <= frame.y0 || ay >= frame.y1 {
                continue;
            }
            let (low, high) = (ax.min(bx), ax.max(bx));
            count += [frame.x0, frame.x1]
                .iter()
                .filter(|&&x| x > low && x < high)
                .count();
        }
    }
    count
}

/// How many sides of two frames run parallel closer than min_gap over a common stretch.
pub fn frame_touches(a: &FrameRect, b: &FrameRect, min_gap: f64) -> usize {
    let mut touches = 0;
    let overlap_x = a.x1.min(b.x1) - a.x0.max(b.x0);
    let overlap_y = a.y1.min(b.y1) - a.y0.max(b.y0);
    if overlap_x > 0.0 {
        for ya in [a.y0, a.y1] {
            for yb in [b.y0, b.y1] {
                if (ya - yb).abs() < min_gap {
                    touches += 1;
                }
            }
        }
    }
    if overlap_y > 0.0 {
        for xa in [a.x0, a.x1] {
            for xb in [b.x0, b.x1] {
                if (xa - xb).abs() < min_gap {
                    touches += 1;
                }
            }
        }
    }
    touches
}
