//! The route terms of the score: what the routes, ports, labels and bundles laid cost. The slot terms, the table of the
//! terms and the prices the router reads too are the score's own; this part sums the routes into them, in the order of
//! a full evaluation.

use crate::routing::bundles::Bundles;
use crate::graph::DiagramGraph;
use crate::routing::labels::LabelPlacement;
use crate::routing::router::{Router, crossroads, line_sides};
use crate::score::{
    BundleSign, ChainEnd, Defect, DefectKind, Score, Term, band_chain_at, direction_price, fan_port_price, frame_crossings, layout_terms,
    size_terms,
};
use crate::settings::ScoreSettings;
use crate::hashing::{HashMap, HashSet};
use std::collections::BTreeMap;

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
    label_score.add(Term::Labels, labels.penalty * costs.label);
    let ends = |edges: &[usize]| edges.iter().flat_map(|&edge| [graph.edges[edge].source, graph.edges[edge].target]).collect();
    for missing in &labels.missing {
        label_score.charge(Term::LabelMissing, costs.label_missing, ends(&missing.edges), missing.edges.clone());
    }
    // A label of a relaxed tier, priced by its tier: a defect of the same kind, so the search looks for its strict place.
    for relaxed in &labels.relaxed {
        let (price, edges) = (costs.label_relaxed[relaxed.tier - 1], &relaxed.label.edges);
        label_score.charge(Term::LabelRelaxed, price, ends(edges), edges.clone());
    }
    // Every label above the best penalty a label can have is a defect, and the best penalty stays outside the defects.
    for placed in &labels.placed {
        let penalty = (placed.penalty - labels.best) * costs.label;
        if penalty > 0.0 {
            let edge = &graph.edges[placed.edge];
            label_score.blame(DefectKind::LabelPoor, penalty, vec![edge.source, edge.target], vec![placed.edge]);
        }
    }
    // A fan's shared label off the trunk: a fixed price, so a slightly longer trunk with the label on it wins.
    if costs.fan_label_off_trunk != 0.0 {
        for placed in labels.placed.iter().filter(|placed| placed.off_fan_trunk()) {
            let fan = placed.fan.expect("a shared label names its fan");
            let (nodes, edges) = (vec![graph.fans[fan].common_node], graph.fans[fan].edges.clone());
            label_score.charge(Term::FanLabelLeaf, costs.fan_label_off_trunk, nodes, edges).fan = Some(fan);
        }
    }
    score.unattributed += labels.placed.len() as f64 * labels.best * costs.label;
    score.parts.splice(labels_at..labels_at, label_score.parts);
    score
        .defects
        .splice(label_defects_at..label_defects_at, label_score.defects);
    score.total = score.parts.iter().map(|(_, value)| value).sum();
    // A covered slot is its node: a defect names a tall node once, whatever slots of it are at fault.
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
pub fn score_routing(genes: &crate::genes::Laying, router: &Router, settings: &ScoreSettings) -> RoutingScore {
    let (graph, slots) = (router.graph(), &router.slots);
    let costs = &settings.costs;
    let multiplier = |edge: usize| settings.importance(graph, edge);
    let length_multiplier = |edge: usize| multiplier(edge) * settings.length_factor(graph, edge);
    let bend_multiplier = |edge: usize| multiplier(edge) * settings.bend_factor(graph, edge);
    let mut score = Score::default();
    let (row, column) = (&genes.row, &genes.column);

    // Unrouted relations.
    for (index, edge) in graph.edges.iter().enumerate() {
        if router.routes[index].is_none() {
            score.charge(Term::Unrouted, costs.unrouted, vec![edge.source, edge.target], vec![index]);
        }
    }

    // Bands routed as lines: no corridor held them whole.
    for &edge in &router.narrow_bands {
        let data = &graph.edges[edge];
        score.charge(Term::BandNarrow, costs.band_narrow, vec![data.source, data.target], vec![edge]);
    }

    // The bundles the routes gather: priced by their signs below, and the lines of one bundle pay what they share
    // once, as the lines of an explicit fan do.
    let bundles = Bundles::gather(graph, row, column, &router.routes, &slots.ports, settings.bundle_fan_ends);
    let shared_group = |edge: usize, group: u32| bundles.shared(graph, edge, group);

    // Length: a fan trunk counts once. A segment shared by several groups (lines of one port) counts once with the
    // largest importance factor. A group's factor is that of its first relation in route order. The group is the
    // graph's: an implicit bundle routes its lines as one group, each still paid at its own importance.
    let mut position_of: HashMap<u32, usize> = HashMap::default();
    let mut group_factors: Vec<(u32, f64)> = Vec::new();
    let crossing_count: usize = router.routes.iter().flatten().map(|route| route.crossings.len()).sum();
    // Every segment of every route: the segment, the position of its group, the group's factor.
    let mut segments: Vec<(usize, usize, f64)> = Vec::with_capacity(crossing_count);
    for route in router.routes.iter().flatten() {
        let group = graph.edges[route.edge].group;
        let position = *position_of.entry(group).or_insert_with(|| {
            group_factors.push((group, length_multiplier(route.edge)));
            group_factors.len() - 1
        });
        let factor = group_factors[position].1;
        segments.extend(route.crossings.windows(2).map(|pair| (crate::routing::bundles::segment_key(pair[0], pair[1]), position, factor)));
    }
    // Sorted by the segment, then the group: sums and defects must not depend on the hash order, or the search is not
    // reproducible. Each group owns its share of length: a segment's largest factor goes to the first group in route
    // order that has it.
    segments.sort_unstable_by_key(|&(segment, position, _)| (segment, position));
    segments.dedup_by_key(|&mut (segment, position, _)| (segment, position));
    let mut length = 0.0;
    let mut length_shares: Vec<(u32, f64)> = group_factors.iter().map(|&(group, _)| (group, 0.0)).collect();
    for groups in segments.chunk_by(|first, second| first.0 == second.0) {
        let largest = groups.iter().map(|&(_, _, factor)| factor).fold(0.0, f64::max);
        let owner = groups.iter().position(|&(_, _, factor)| factor == largest).expect("a segment has a group");
        length += largest;
        length_shares[groups[owner].1].1 += largest * costs.length;
    }
    score.add(Term::Length, length * costs.length);

    // Bends with growing cost; detour — the route is much longer than the straight distance. The lines of one group
    // pay what they share once, in relation order: a turn an earlier line of the group made at
    // the same point the same way is not paid again, and the detour is read on the line's own part — from the end of
    // the steps it shares with earlier lines of the group from its start to the start of those it shares to its end.
    // `too_many_bends` and the complex route still count every bend of the line.
    let mut group_steps: HashMap<u32, HashSet<(usize, usize)>> = HashMap::default();
    let mut group_turns: HashMap<u32, HashSet<Turn>> = HashMap::default();
    // The points where a band of the group turned off a piece, with the direction it came along.
    let mut group_forks: HashMap<u32, HashSet<((i32, i32), (i32, i32))>> = HashMap::default();
    for route in router.routes.iter().flatten() {
        let edge = &graph.edges[route.edge];
        let (own_bends, start, end, own_length) = {
            let crossings = &route.crossings;
            let steps = group_steps.entry(shared_group(route.edge, route.group)).or_default();
            let step = |index: usize| {
                let (from, to) = (crossings[index], crossings[index + 1]);
                (from.min(to), from.max(to))
            };
            let count = route.length;
            let prefix = (0..count).take_while(|&index| steps.contains(&step(index))).count();
            let suffix = (0..count - prefix).take_while(|&back| steps.contains(&step(count - 1 - back))).count();
            steps.extend((0..count).map(step));
            let turns = group_turns.entry(shared_group(route.edge, route.group)).or_default();
            let route_turns: Vec<Turn> = route.points.windows(3).map(turn).collect();
            // A band turning off a piece at the point where an earlier band of its group turned off it, either way,
            // shares that turn: the fork of a band trunk.
            let forks = graph.band(route.edge).is_some()
                .then(|| group_forks.entry(shared_group(route.edge, route.group)).or_default());
            let shared_turns = route_turns
                .iter()
                .filter(|&&(point, from, to)| {
                    turns.contains(&(point, from, to)) || forks.as_ref().is_some_and(|forks| forks.contains(&(point, from)))
                })
                .count();
            if let Some(forks) = forks {
                forks.extend(route_turns.iter().map(|&(point, from, _)| (point, from)));
            }
            turns.extend(route_turns);
            (
                route.bends - shared_turns,
                slots.crossing_position(crossings[prefix]),
                slots.crossing_position(crossings[count - suffix]),
                count - prefix - suffix,
            )
        };
        let mut penalty = 0.0;
        for made in 0..own_bends {
            penalty += settings.bend(made);
        }
        if route.bends > settings.soft_bends {
            penalty += (route.bends - settings.soft_bends) as f64 * costs.too_many_bends;
        }
        penalty *= bend_multiplier(route.edge);
        score.add(Term::Bends, penalty);
        let direct = (start.0 - end.0).abs() + (start.1 - end.1).abs();
        let detour = (own_length as f64 - direct as f64 - settings.detour_allowance).max(0.0);
        if detour > 0.0 {
            score.add(Term::Detour, detour * costs.detour * length_multiplier(route.edge));
        }
        // A line whose turns and detour all belong to earlier lines of its group pays nothing and is no defect. The
        // detour term of the score carries the importance factor; the defect carries it too.
        let ends = || (vec![edge.source, edge.target], vec![route.edge]);
        if (route.bends >= 3 || detour > 0.0) && (penalty > 0.0 || detour > 0.0) {
            let (nodes, edges) = ends();
            score.blame(DefectKind::ComplexRoute, penalty + detour * costs.detour * length_multiplier(route.edge), nodes, edges);
        } else if penalty > 0.0 {
            let (nodes, edges) = ends();
            score.blame(DefectKind::Step, penalty, nodes, edges);
        }
    }

    // Extra frame crossings: a relation leaves a frame and comes back. Needed ones are frames that separate the ends.
    // The borders of the author's grid are crossed for free: neither counted nor needed.
    let authored = |container: &usize| graph.containers[*container].area.is_none();
    for route in router.routes.iter().flatten() {
        let edge = &graph.edges[route.edge];
        // A chain holds each container once: the authored ones of one end's chain and not of the other's.
        let only_in = |chain: &[usize], other: &[usize]| chain.iter().filter(|&container| authored(container) && !other.contains(container)).count();
        let (source_chain, target_chain) = (&graph.nodes[edge.source].container_chain, &graph.nodes[edge.target].container_chain);
        let needed = only_in(source_chain, target_chain) + only_in(target_chain, source_chain);
        // A frame the relation's own fan crosses, and the relation need not: it joins its trunk there, the trunk's
        // crossing is the fan's, and the relation counts none of its own (`DiagramGraph::fan_crosses`).
        let own = |container: usize| source_chain.contains(&container) != target_chain.contains(&container);
        let actual: usize = slots
            .frame_rects
            .iter()
            .filter(|frame| authored(&frame.container))
            .filter(|frame| own(frame.container) || !graph.fan_crosses(route.edge, frame.container))
            .map(|frame| frame_crossings(&route.points, frame))
            .sum();
        let extra = actual.saturating_sub(needed);
        if extra == 0 {
            continue;
        }
        let penalty = extra as f64 * costs.frame_crossing * multiplier(route.edge);
        score.charge(Term::FrameCrossing, penalty, vec![edge.source, edge.target], vec![route.edge]);
    }

    // Lines outside the grid: the rails of a relation's route beyond the outer rectangle of the author's grid.
    if slots.grid_outline.is_some() && costs.grid_outside > 0.0 {
        for route in router.routes.iter().flatten() {
            let outside: f64 = route.points.windows(2).map(|pair| slots.outside_grid(pair[0], pair[1])).sum();
            if outside == 0.0 {
                continue;
            }
            let edge = &graph.edges[route.edge];
            let penalty = outside * costs.grid_outside * multiplier(route.edge);
            score.charge(Term::GridOutside, penalty, vec![edge.source, edge.target], vec![route.edge]);
        }
    }

    // Junctions: two lines cross at a point — sharing neither the side they come in by nor the one they go out by — and
    // some line turns there. A merge or a fork alone reads at once, however many sides its lines come from.
    {
        let width = slots.width;
        // Every point of every route: the point, the relation, the sides its line takes there; by the point, in route
        // order at one point.
        let mut at: Vec<(usize, usize, [usize; 2])> = Vec::with_capacity(crossing_count);
        for route in router.routes.iter().flatten() {
            at.extend(route.crossings.iter().enumerate().map(|(index, &point)| (point, route.edge, line_sides(route, index, width))));
        }
        at.sort_by_key(|&(point, _, _)| point);
        let mut lines = Vec::new();
        for passes in at.chunk_by(|first, second| first.0 == second.0) {
            lines.clear();
            lines.extend(passes.iter().map(|&(_, _, sides)| sides));
            if !crossroads(&lines) {
                continue;
            }
            let mut edges: Vec<usize> = Vec::new();
            for &(_, edge, _) in passes {
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
            // The lines of one group — a fan on its spine — are spared, and a fork or a merge of one group's own lines —
            // a fan's or a bundle's — is never a junction.
            let groups: HashSet<u32> = edges.iter().map(|&edge| graph.edges[edge].group).collect();
            let one_group = || {
                edges.iter().map(|&edge| shared_group(edge, graph.edges[edge].group)).collect::<HashSet<u32>>().len() < 2
            };
            if groups.len() < 2 || one_group() {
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
            score.charge(Term::Junction, penalty, Vec::new(), edges);
        }
    }

    // Crossings: foreign groups horizontally and vertically at one crossing.
    let mut edges_of_group: HashMap<u32, Vec<usize>> = HashMap::default();
    for (index, edge) in graph.edges.iter().enumerate() {
        edges_of_group.entry(edge.group).or_default().push(index);
    }
    // The relations of a routing group at a crossing: an implicit bundle's group by its lines that pass there,
    // each paid at its own importance; any other by the graph's group.
    let bundled: HashSet<u32> = router.bundle_groups.values().copied().collect();
    let edges_at = |group: u32, crossing: usize| -> Vec<usize> {
        let passing: Vec<usize> = if bundled.contains(&group) {
            router.routes.iter().flatten().filter(|route| route.group == group && route.crossings.contains(&crossing)).map(|route| route.edge).collect()
        } else {
            Vec::new()
        };
        if passing.is_empty() { edges_of_group[&group].clone() } else { passing }
    };
    // Lines of one bundle crossing each other — one line group across itself, or two of its line groups: a broken
    // sign, priced with its key.
    let mut bundles_of_group: HashMap<u32, Vec<usize>> = HashMap::default();
    if costs.signs.crossing > 0.0 {
        for (index, bundle) in bundles.list.iter().enumerate() {
            for &edge in bundle.gathered().into_iter().flat_map(|lines| &lines.edges) {
                let of_group = bundles_of_group.entry(graph.edges[edge].group).or_default();
                if !of_group.contains(&index) {
                    of_group.push(index);
                }
            }
        }
    }
    let mut bundle_crossings = vec![0usize; bundles.list.len()];
    for crossing in 0..slots.crossing_count() {
        let (horizontal, vertical) = router.straight_groups_at(crossing);
        if horizontal == 0 || vertical == 0 {
            continue;
        }
        if let (Some(first), Some(second)) = (bundles_of_group.get(&horizontal), bundles_of_group.get(&vertical)) {
            for &bundle in first.iter().filter(|bundle| second.contains(bundle)) {
                bundle_crossings[bundle] += 1;
                score.add(Term::BundleSigns, costs.signs.crossing);
            }
        }
        if horizontal == vertical {
            continue;
        }
        score.crossings += 1;
        let (mut edges, across) = (edges_at(horizontal, crossing), edges_at(vertical, crossing));
        let penalty = costs.crossing * edges.iter().chain(&across).map(|&edge| multiplier(edge)).fold(f64::MIN, f64::max);
        edges.extend(across);
        score.charge(Term::Crossings, penalty, Vec::new(), edges);
    }

    // Parallel lines: a corridor between two columns or two rows with lines on more than one rail side by side.
    // Lines of one trunk lie on one rail and count once. In every slot along the corridor each rail beyond the
    // first costs corridor_rails: lines side by side along the whole corridor pay more than over one slot.
    if costs.corridor_rails > 0.0 {
        for vertical in [true, false] {
            // Bands of the node columns (rows): a line between two bands runs in a corridor.
            // A tall node gives the band of every row it covers: the corridors between them stay corridors.
            let mut bands: Vec<(f64, f64)> = slots
                .node_boxes
                .iter()
                .flat_map(|node| {
                    let (first, last) = match vertical {
                        true => (0, 0),
                        false => (slots.row_of(node.y0 as i32), slots.row_of(node.y1 as i32)),
                    };
                    (first..=last).map(move |covered| match (vertical, first == last) {
                        (true, _) => (node.x0, node.x1),
                        (false, true) => (node.y0, node.y1),
                        (false, false) => {
                            let top = slots.row_starts[covered] as f64;
                            (top, top + node.y1 - slots.row_starts[last] as f64)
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
            // Slots along the corridor: a row (a column) with the gap after it; the margins join the outer slots.
            let starts = if vertical { &slots.row_starts } else { &slots.column_starts };
            let end = if vertical { slots.height } else { slots.width } as i32;
            let mut bounds: Vec<i32> = vec![0];
            bounds.extend(starts.iter().skip(1).copied());
            bounds.push(end);
            for rails in corridors.values() {
                // In each slot: the most rails occupied side by side; every rail beyond the first is paid.
                let mut extra = 0;
                for slot in bounds.windows(2) {
                    let mut events: Vec<(i32, i32)> = Vec::new();
                    for (spans, _) in rails.values() {
                        let mut clipped: Vec<(i32, i32)> = spans
                            .iter()
                            .map(|&(from, to)| (from.max(slot[0]), to.min(slot[1])))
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
                    let mut edges: Vec<usize> = rails.values().flat_map(|(_, edges)| edges.iter().copied()).collect();
                    edges.sort_unstable();
                    edges.dedup();
                    score.charge(Term::Parallel, extra as f64 * costs.corridor_rails, Vec::new(), edges);
                }
            }
        }
    }

    // Flow direction: main relations left to right; without main ones — all, with a smaller weight.
    // The lines of one group that end in one point by one shared last piece draw one arrow: it is paid once, at the largest price among them; a line pays only what its arrow costs above the price paid before.
    let mut arrows_paid: HashMap<(u32, (i32, i32), (i32, i32)), f64> = HashMap::default();
    for (index, edge) in graph.edges.iter().enumerate() {
        let (penalty, column_delta, row_delta) = direction_price(graph, settings, row, column, index);
        let frame = graph.edge_frame[index];
        if penalty > 0.0 {
            score.add(Term::Direction, penalty);
            let kind = if column_delta < 0 { DefectKind::Reverse } else { DefectKind::Direction };
            score.blame(kind, penalty, vec![edge.source, edge.target], vec![index]);
        }
        // An arrow looks best pointing right, then down; left and up are worse — read in the frame of the relation,
        // as the direction above. The penalty uses the last route segment, times the importance factor for a main
        // relation. Without a route — by nodes.
        let (screen_x, screen_y) = match &router.routes[index] {
            Some(route) => {
                let last = route.points[route.points.len() - 1];
                let before = route.points[route.points.len() - 2];
                (last.0 - before.0, last.1 - before.1)
            }
            None => (column[edge.target] - column[edge.source], graph.rows_apart(row, edge.source, edge.target)),
        };
        let (arrow_x, arrow_y) = frame.turn(screen_x, screen_y);
        // The arrow costs only when it disagrees with where the target stands: a target to the right expects an arrow to
        // the right, below — down, right and below — either. A target left or above already pays the direction costs
        // for going there, so its arrow pointing there is free; entering it from the far side still costs.
        let arrow = settings.arrow((arrow_x, arrow_y), (column_delta as f64, row_delta as f64));
        let mut arrow_penalty = arrow * multiplier(index);
        if let Some(route) = &router.routes[index] {
            let last = route.points[route.points.len() - 1];
            let key = (shared_group(index, route.group), last, (screen_x.signum(), screen_y.signum()));
            let paid = arrows_paid.entry(key).or_insert(0.0);
            (arrow_penalty, *paid) = ((arrow_penalty - *paid).max(0.0), paid.max(arrow_penalty));
        }
        if arrow > 0.0 && arrow_penalty > 0.0 {
            score.charge(Term::Arrow, arrow_penalty, vec![edge.target], vec![index]);
        }
    }

    // Extra ports: each port of a side beyond its middle one that relations use, once however many use it. The lines
    // of a multiport — relations of other looks at one port — use one port.
    if costs.extra_port > 0.0 {
        for (port, uses) in router.port_uses.iter().enumerate() {
            if !slots.ports[port].extra || uses.is_empty() {
                continue;
            }
            let edges = uses.iter().map(|port_use| port_use.edge).collect();
            score.charge(Term::ExtraPort, costs.extra_port, vec![slots.ports[port].node], edges);
        }
    }

    // Shared ports: each extra group at a port. Entry and exit at one point cost mixed_port; several exits or
    // entries are free but for a group joining the same pair of nodes as an earlier one: parallel_shared_port.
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
        let (term, penalty) = if mixed {
            (Term::MixedPort, costs.mixed_port * (groups.len() - 1) as f64)
        } else {
            let mut parallel = 0.0;
            for index in 1..groups.len() {
                let joins_earlier = groups[..index].iter().any(|(_, earlier)| {
                    earlier.iter().any(|&first| {
                        groups[index].1.iter().any(|&second| graph.same_node_pair(first, second))
                    })
                });
                if joins_earlier {
                    parallel += costs.parallel_shared_port;
                }
            }
            (Term::ParallelSharedPort, parallel)
        };
        // A port of mixed directions has its part even at no price; it is a defect only at a price.
        if penalty > 0.0 {
            score.charge(term, penalty, vec![slots.ports[port].node], uses.iter().map(|port_use| port_use.edge).collect());
        } else if mixed {
            score.add(term, penalty);
        }
    }

    // Fork on neighbouring rails: relations of one port turn off a shared segment in one slot but not at one point.
    for (first, second) in router.misaligned_forks() {
        score.charge(Term::SplitMisaligned, costs.fork_misaligned, Vec::new(), vec![first, second]);
    }

    // Split fans: allowed, but penalised.
    for &fan in &genes.split_fans {
        score.charge(Term::FanSplit, costs.fan_split, graph.fans[fan].nodes(), graph.fans[fan].edges.clone()).fan = Some(fan);
    }

    // Far block: the members of a fan in a line across the axis from the shared node, but not in the next line. The
    // rails of the lines between are trunk length the block would not need next to the shared node.
    for (fan_index, fan) in graph.fans.iter().enumerate() {
        let rows: Vec<i32> = fan.members.iter().map(|&member| row[member]).collect();
        let columns: Vec<i32> = fan.members.iter().map(|&member| column[member]).collect();
        let span = |values: &[i32]| values.iter().max().unwrap() - values.iter().min().unwrap();
        let (column_span, misalignment) = (span(&columns), span(&rows).min(span(&columns)));
        let last_row = |node: usize| row[node] + graph.span_of(node) - 1;
        if misalignment == 0
            && fan.members.len() >= 2
            && !genes.split_fans.contains(&fan_index)
            && let Some(route) = router.routes[fan.edges[0]].as_ref()
            && let Some(share) = length_shares.iter_mut().find(|(group, _)| *group == graph.edges[route.edge].group)
        {
            // Rows are counted between the nearest rows of the members and of the shared node: the next line after a
            // tall shared node is the one under its last row.
            let (starts, line, common) = if column_span == 0 {
                (&slots.column_starts, columns[0], column[fan.common_node])
            } else {
                let (top, bottom) = (row[fan.common_node], last_row(fan.common_node));
                let nearest = fan.members.iter().map(|&member| last_row(member)).max().unwrap();
                if rows[0] > bottom {
                    (&slots.row_starts, rows[0], bottom)
                } else if nearest < top {
                    (&slots.row_starts, nearest, top)
                } else {
                    (&slots.row_starts, top, top)
                }
            };
            let next = common + (line - common).signum();
            let excess_rails = match (starts.get(line as usize), starts.get(next as usize)) {
                (Some(&at), Some(&near)) if line != common && line != next => (at - near).abs() as f64,
                _ => 0.0,
            };
            let far = (excess_rails * length_multiplier(fan.edges[0]) * costs.length).min(share.1);
            if far > 0.0 {
                share.1 -= far;
                score.blame(DefectKind::FarFan, far, fan.nodes(), fan.edges.clone()).fan = Some(fan_index);
            }
        }
    }
    // Bundles, explicit and gathered alike, by their signs. A relation of a bundle outside its lines breaks the sign
    // «port» when it leaves (enters) the shared node by another port than the lines, «side» when only its end is
    // entered (left) from another side. Without lines no relation alone is the odd one: one defect names them all. A
    // bundle pays for every other sign it breaks. A gathered bundle has a defect per sign; a sign whose moves can not
    // mend it is priced but spends no move. An explicit fan has the one defect `fan` with the sum, and with `shape`
    // when it is off the shape of a fan: its moves place it whole.
    if costs.prices_bundles() {
        for (index, bundle) in bundles.list.iter().enumerate() {
            let lines = bundle.gathered();
            // A relation the port plan parts from every line of the bundle — their heads would crowd at one port
            // (`port_plan::parted_at_node`) — stands apart by the plan's rule: the bundle does not count it.
            let parted = |edge: usize| {
                bundle.lines.as_ref().is_some_and(|part| {
                    !part.edges.contains(&edge) && part.edges.iter().all(|&line| crate::routing::port_plan::parted_at_node(router, edge, line, bundle.outgoing))
                })
            };
            let apart = bundle.relations.iter().filter(|&&edge| parted(edge)).count();
            let out = bundle.out().saturating_sub(apart);
            let mut broken: Vec<Defect> = Vec::new();
            if out > 0 && costs.prices_out() {
                let (mut off_port, mut off_side): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
                for &edge in &bundle.relations {
                    if lines.is_some_and(|lines| lines.edges.contains(&edge)) || parted(edge) {
                        continue;
                    }
                    let at_port = match (&bundle.lines, &router.routes[edge]) {
                        (Some(part), Some(route)) => {
                            let port = if bundle.outgoing { route.source_port } else { route.target_port };
                            crate::routing::bundles::one_port(graph, &slots.ports, part.port, port)
                        }
                        _ => false,
                    };
                    if at_port { off_side.push(edge) } else { off_port.push(edge) }
                }
                let defects = if lines.is_some() {
                    vec![(BundleSign::Port, off_port), (BundleSign::Side, off_side)]
                } else {
                    let sign = if off_port.is_empty() { BundleSign::Side } else { BundleSign::Port };
                    off_port.extend(off_side);
                    vec![(sign, off_port)]
                };
                let count = defects.len();
                for (sign, edges) in defects.into_iter().filter(|(_, edges)| !edges.is_empty()) {
                    let price = match (sign, bundle.explicit) {
                        (BundleSign::Port, Some(fan)) => fan_port_price(graph, &graph.fans[fan], settings),
                        (BundleSign::Port, None) => costs.signs.port.gathered,
                        _ => costs.signs.side,
                    };
                    // Without lines the defect carries the whole charge of the bundle.
                    let paid = if count == 1 { out } else { edges.len() } as f64 * price;
                    if paid <= 0.0 {
                        continue;
                    }
                    let mut nodes = vec![bundle.node];
                    nodes.extend(edges.iter().map(|&edge| bundle.end_of(graph, edge)));
                    let mut defect = Defect::new(DefectKind::Bundle(sign), paid, nodes, edges);
                    defect.side = bundle.lines.as_ref().map(|part| if sign == BundleSign::Port { part.port_side } else { part.end_side });
                    broken.push(defect);
                }
            }
            let mut signs = crate::routing::bundles::Signs::default();
            if let Some(lines) = lines {
                let mut ends: Vec<usize> = lines.edges.iter().map(|&edge| bundle.end_of(graph, edge)).collect();
                ends.sort_unstable();
                ends.dedup();
                // Lines into the rows of a tall node's side, by several of its ports, run side by side: no trunk to share.
                let port_of = |edge: usize| {
                    router.routes[edge].as_ref().map(|route| if bundle.outgoing { route.source_port } else { route.target_port })
                };
                let one_actual_port = lines.edges.iter().all(|&edge| port_of(edge) == Some(lines.port));
                let trunk = (costs.signs.trunk > 0.0 && one_actual_port)
                    .then(|| crate::routing::bundles::trunk_measure(&router.routes, &lines.edges));
                signs = crate::routing::bundles::signs(
                    graph,
                    bundle.node,
                    &ends,
                    row,
                    column,
                    trunk,
                    settings.fan_trunk_ratio,
                    bundle_crossings[index],
                );
                let mut all = vec![bundle.node];
                all.extend(&ends);
                let mendable = |culprits: &[usize]| crate::routing::bundles::bundle_mendable(graph, &ends, culprits);
                let priced = [
                    (BundleSign::Trunk, if signs.no_trunk { costs.signs.trunk } else { 0.0 }, all.clone(), true),
                    (BundleSign::Line, signs.line as f64 * costs.signs.line, ends.clone(), mendable(&ends)),
                    (BundleSign::Gap, signs.gap as f64 * costs.signs.gap, ends.clone(), mendable(&ends)),
                    (
                        BundleSign::Facing,
                        signs.comb * costs.signs.comb + (signs.center - signs.center_floor) * costs.signs.center.of(bundle.explicit.is_some()),
                        vec![bundle.node],
                        mendable(&[bundle.node]),
                    ),
                    (BundleSign::Crossing, signs.crossings as f64 * costs.signs.crossing, ends.clone(), true),
                ];
                for (sign, penalty, nodes, mendable) in priced {
                    if penalty > 0.0 {
                        let mut defect = Defect::new(DefectKind::Bundle(sign), penalty, nodes, lines.edges.clone());
                        defect.mendable = mendable;
                        broken.push(defect);
                    }
                }
            }
            for defect in &broken {
                match defect.kind {
                    DefectKind::Bundle(BundleSign::Port | BundleSign::Side) => score.add(Term::Bundle, defect.penalty),
                    // The crossings are in the part already: the crossing scan counted them.
                    DefectKind::Bundle(BundleSign::Crossing) => {}
                    _ => score.add(Term::BundleSigns, defect.penalty),
                }
            }
            let Some(fan) = bundle.explicit else {
                score.defects.extend(broken);
                continue;
            };
            let mut penalty: f64 = broken.iter().map(|defect| defect.penalty).sum();
            if out > 0 || signs.no_trunk || signs.line > 0 || signs.comb > 0.0 {
                score.add(Term::BundleSigns, costs.signs.shape);
                penalty += costs.signs.shape;
            }
            if penalty > 0.0 {
                score.blame(DefectKind::Fan, penalty, graph.fans[fan].nodes(), graph.fans[fan].edges.clone()).fan = Some(fan);
            }
        }
    }

    // Length of each group: its relations and their ends.
    let mut group_edges: HashMap<u32, Vec<usize>> = HashMap::default();
    for route in router.routes.iter().flatten() {
        group_edges.entry(graph.edges[route.edge].group).or_default().push(route.edge);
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
        score.blame(DefectKind::Length, share, nodes, edges);
    }

    // Labels — finish_score inserts them; the place is remembered.
    let labels_at = score.parts.len();
    let label_defects_at = score.defects.len();

    layout_terms(graph, genes, slots, settings, &mut score);

    // A band chain through a node: the bands of one look that enter a node and leave it pay `band_chain_at` —
    // off one level through opposite sides, a turn through adjacent ones; a fan or a merge its best branch.
    if !graph.band_chains.is_empty() && costs.prices_band_chain() {
        let ports = &slots.ports;
        let end = |edge: usize, at_target: bool| {
            router.routes[edge].as_ref().map(|route| {
                let port = &ports[if at_target { route.target_port } else { route.source_port }];
                ChainEnd { edge, side: port.side, x: port.x, y: port.y, importance: multiplier(edge) }
            })
        };
        let mut chain_nodes: BTreeMap<usize, [Vec<ChainEnd>; 2]> = BTreeMap::new();
        for edge in 0..graph.edges.len() {
            let data = &graph.edges[edge];
            for (at_target, node) in [(true, data.target), (false, data.source)] {
                if !graph.chain_partners(edge, at_target).is_empty()
                    && let Some(end) = end(edge, at_target)
                {
                    chain_nodes.entry(node).or_default()[usize::from(!at_target)].push(end);
                }
            }
        }
        for (node, [ins, outs]) in &chain_nodes {
            let penalty = band_chain_at(graph, costs, ins, outs);
            if penalty > 0.0 {
                let edges: Vec<usize> = ins.iter().chain(outs).map(|end| end.edge).collect();
                let far = ins.iter().map(|end| graph.edges[end.edge].source).chain(outs.iter().map(|end| graph.edges[end.edge].target));
                score.charge(Term::BandChain, penalty, std::iter::once(*node).chain(far).collect(), edges);
            }
        }
    }

    let points: Vec<&[(i32, i32)]> = router.routes.iter().flatten().map(|route| route.points.as_slice()).collect();
    size_terms(graph, genes, slots, &points, settings, &mut score);

    RoutingScore {
        score,
        labels_at,
        label_defects_at,
    }
}

/// A turn of a line: the point and the directions in and out of it.
type Turn = ((i32, i32), (i32, i32), (i32, i32));

/// The turn at the middle of three successive points of a line.
fn turn(points: &[(i32, i32)]) -> Turn {
    let direction = |from: (i32, i32), to: (i32, i32)| ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    (points[1], direction(points[0], points[1]), direction(points[1], points[2]))
}
