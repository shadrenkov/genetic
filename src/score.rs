//! Layout score and defects. The score is a sum of "metric × weight" penalties; lower is better.
//! A defect names the culprits: nodes, relations, containers. The search picks mutations by defects.

use crate::bundles::{BundleSign, Bundles};
use crate::genes::Genes;
use crate::graph::{DiagramGraph, Fan};
use crate::slots::{Axis, FrameRect, Side, SlotLayout, side_axis, used_extent};
use crate::labels::LabelPlacement;
use crate::router::{Router, crossroads, line_sides};
use crate::settings::{ScoreSettings, SizeCosts};
use crate::sizes::container_slot_rect;
use std::collections::BTreeMap;
use crate::hashing::{HashMap, HashSet};

/// The noise of float sums: two prices or scores closer than this are equal, a score is lower only by more.
pub const ROUNDING: f64 = 1e-9;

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
    /// A fan's shared label off the trunk of the fan.
    FanLabelLeaf,
    /// A relation's line runs outside the outer rectangle of the author's grid.
    GridOutside,
    /// The content of a cell of the author's grid stands off the cell's centre.
    GridOffCentre,
    Frame,
    ContainerEmpty,
    FlowGap,
    /// A relation runs up, down or diagonally instead of to the right.
    Direction,
    /// A relation with one or two bends between nodes that could stand on one line.
    Step,
    /// The arrow points against where its target stands.
    Arrow,
    /// Length of a group's lines: a relation or a fan.
    Length,
    /// A fan block stands lines away from the shared node: the extra trunk length.
    FarFan,
    /// Room beyond the lower bound of the spec: area, rows, size, added rails.
    ExcessSpace,
    /// A tall node sticks out below the bottoms, or above the tops, of all other nodes.
    StickOut,
    /// A band enters a node and a band of its look leaves it off its level, or by an adjacent side: the chain jogs or
    /// turns there.
    BandChain,
    /// A broken sign of a gathered bundle.
    Bundle(BundleSign),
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
            DefectKind::GridOutside => "gridOutside",
            DefectKind::GridOffCentre => "gridOffCentre",
            DefectKind::Frame => "frame",
            DefectKind::ContainerEmpty => "containerEmpty",
            DefectKind::FlowGap => "flowGap",
            DefectKind::Direction => "direction",
            DefectKind::Step => "step",
            DefectKind::Arrow => "arrow",
            DefectKind::Length => "length",
            DefectKind::FarFan => "farFan",
            DefectKind::ExcessSpace => "excessSpace",
            DefectKind::StickOut => "stickOut",
            DefectKind::BandChain => "bandChain",
            DefectKind::Bundle(_) => "bundle",
            DefectKind::Any => "any",
        }
    }
}

/// The table of the terms: every term of the score once, in the order of the defect table, with the name a score
/// record gives it and the kinds of the defects its points belong to — the first is the one `Score::charge` names.
macro_rules! terms {
    ($($term:ident $name:literal: $($kind:ident$(($sign:ident))?),+;)+) => {
        /// A term of the score.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Term {
            $($term),+
        }

        impl Term {
            pub const ALL: &'static [Term] = &[$(Term::$term),+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Term::$term => $name),+
                }
            }

            pub fn defects(self) -> &'static [DefectKind] {
                match self {
                    $(Term::$term => &[$(DefectKind::$kind$((BundleSign::$sign))?),+]),+
                }
            }
        }
    };
}

terms! {
    Unrouted "unrouted": Unrouted;
    BandNarrow "bandNarrow": Unrouted;
    Bends "bends": ComplexRoute, Step;
    Detour "detour": ComplexRoute;
    FrameCrossing "frameCrossing": ComplexRoute;
    GridOutside "gridOutside": GridOutside;
    Crossings "crossings": Crossing;
    Junction "junction": Crossing;
    Parallel "parallel": Crossing;
    Direction "direction": Direction, Reverse;
    Arrow "arrow": Arrow;
    ParallelSharedPort "parallelSharedPort": SharedPort;
    MixedPort "mixedPort": SharedPort;
    ExtraPort "extraPort": SharedPort;
    SplitMisaligned "splitMisaligned": SplitMisaligned;
    FanSplit "fanSplit": Fan;
    Length "length": Length, FarFan;
    LabelMissing "labelMissing": Label;
    LabelRelaxed "labelRelaxed": Label;
    Labels "labels": LabelPoor;
    FanLabelLeaf "fanLabelLeaf": FanLabelLeaf;
    FrameAlign "frameAlign": Frame;
    FlowSize "flowSize": Frame;
    FlowLine "flowLine": Frame;
    ContainerEmpty "containerEmpty": ContainerEmpty;
    SparseLine "sparseLine": ContainerEmpty;
    GridOffCentre "gridOffCentre": GridOffCentre;
    GridAlong "gridAlong": GridOffCentre;
    FlowGap "flowGap": FlowGap;
    Area "area": ExcessSpace;
    Rows "rows": ExcessSpace;
    Size "size": ExcessSpace;
    Expansion "expansion": ExcessSpace;
    StickOut "stickOut": StickOut;
    BandChain "bandChain": BandChain;
    Bundle "bundle": Bundle(Port), Bundle(Side), Fan;
    BundleSigns "bundleSigns": Bundle(Trunk), Bundle(Crossing), Bundle(Line), Bundle(Gap), Bundle(Facing), Fan;
}

#[derive(Debug, Clone)]
pub struct Defect {
    pub kind: DefectKind,
    pub penalty: f64,
    pub nodes: Vec<usize>,
    pub edges: Vec<usize>,
    pub containers: Vec<usize>,
    pub fan: Option<usize>,
    /// A bundle's sign `port` or `side`: the side the relations of the defect should take — of the shared node (`nodes[0]`) for
    /// `port`, of their ends for `side`.
    pub side: Option<Side>,
    /// False — a sign the moves can not mend: priced, but the search spends no move on it.
    pub mendable: bool,
}

impl Defect {
    pub fn new(kind: DefectKind, penalty: f64, nodes: Vec<usize>, edges: Vec<usize>) -> Defect {
        Defect {
            kind,
            penalty,
            nodes,
            edges,
            containers: Vec::new(),
            fan: None,
            side: None,
            mendable: true,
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
    /// The part of the total no defect names — the lower bound of area, rows and size for the spec, and the best
    /// penalty of every placed label. Every other point of the total belongs to a defect.
    pub unattributed: f64,
}

impl Score {
    /// Adds to a term: its part of the total, no defect.
    fn add(&mut self, term: Term, value: f64) {
        let part = term.name();
        match self.parts.iter_mut().find(|(name, _)| *name == part) {
            Some((_, sum)) => *sum += value,
            None => self.parts.push((part, value)),
        }
    }

    /// A defect naming its culprits, no part: its points are in the terms already.
    fn blame(&mut self, kind: DefectKind, penalty: f64, nodes: Vec<usize>, edges: Vec<usize>) -> &mut Defect {
        self.defects.push(Defect::new(kind, penalty, nodes, edges));
        self.defects.last_mut().expect("a defect is pushed")
    }

    /// Charges a term: its part of the total and a defect of its kind with the same penalty.
    fn charge(&mut self, term: Term, penalty: f64, nodes: Vec<usize>, edges: Vec<usize>) -> &mut Defect {
        self.add(term, penalty);
        self.blame(term.defects()[0], penalty, nodes, edges)
    }

    /// The value of a term; 0 for a term the score has not.
    pub fn part(&self, term: Term) -> f64 {
        self.parts.iter().find(|(name, _)| *name == term.name()).map_or(0.0, |(_, value)| *value)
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
pub fn score_routing(genes: &Genes, router: &Router, settings: &ScoreSettings) -> RoutingScore {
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
        segments.extend(route.crossings.windows(2).map(|pair| (crate::bundles::segment_key(pair[0], pair[1]), position, factor)));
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
        let actual: usize = slots
            .frame_rects
            .iter()
            .filter(|frame| authored(&frame.container))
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
            let out = bundle.out();
            let mut broken: Vec<Defect> = Vec::new();
            if out > 0 && costs.prices_out() {
                let (mut off_port, mut off_side): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
                for &edge in &bundle.relations {
                    if lines.is_some_and(|lines| lines.edges.contains(&edge)) {
                        continue;
                    }
                    let at_port = match (&bundle.lines, &router.routes[edge]) {
                        (Some(part), Some(route)) => {
                            let port = if bundle.outgoing { route.source_port } else { route.target_port };
                            crate::bundles::one_port(graph, &slots.ports, part.port, port)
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
            let mut signs = crate::bundles::Signs::default();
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
                    .then(|| crate::bundles::trunk_measure(&router.routes, &lines.edges));
                signs = crate::bundles::signs(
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
                let mendable = |culprits: &[usize]| crate::bundles::bundle_mendable(graph, &ends, culprits);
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

/// The price of the direction of a relation by the slots of its ends, and the steps forward and across in the frame of
/// the relation: main relations left to right; without main ones — all, with a smaller weight. The routing score and
/// the rough score of the quick mode read it alike.
pub fn direction_price(graph: &DiagramGraph, settings: &ScoreSettings, row: &[i32], column: &[i32], index: usize) -> (f64, i32, i32) {
    let costs = &settings.costs;
    let edge = &graph.edges[index];
    let flow_all = !graph.has_primary_edges;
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
    // Above and below are read by the rows the nodes cover: nodes stand level when the middle row of one lies
    // among the rows of the other, so a node beside any row of a tall one is level with it.
    // A relation between items of a flow of one axis is read in the frame of the flow: `column_delta` is the step
    // forward and `row_delta` the step across, to the side a reading turns to.
    let frame = graph.edge_frame[index];
    let (column_delta, row_delta) = frame.turn(
        column[edge.target] - column[edge.source],
        graph.rows_apart(row, edge.source, edge.target),
    );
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
    (penalty, column_delta, row_delta)
}

/// The terms of a layout that need no route: the content of the cells of the grid, empty slots of frames, sparse lines,
/// the alignment of sibling frames, the lines, sizes and gaps of flow items, tall nodes sticking out. The routing score
/// and the rough score of the quick mode (`proxy`) add them alike.
pub fn layout_terms(graph: &DiagramGraph, genes: &Genes, slots: &SlotLayout, settings: &ScoreSettings, score: &mut Score) {
    let costs = &settings.costs;
    let (row, column) = (&genes.row, &genes.column);
    // Content off the centre of its cell: the empty slots of a cell of the grid on one side of what it holds against
    // those on the other — above and below in a grid of rows, left and right in a grid of columns, both in a table.
    // The culprits stand on the crowded side: on the line of the content nearer to its border.
    if costs.grid_off_centre > 0.0 && !graph.grid_bindings.is_empty() {
        let bound = crate::flows::all_bound_rects(graph, genes);
        for (index, container) in graph.containers.iter().enumerate() {
            let Some(area) = container.area else { continue };
            let (content, band) = (container_slot_rect(graph, index, row, column), bound[index]);
            let axes = [
                (area.row.is_some(), (content.first_row - band.first_row, band.last_row - content.last_row), (content.first_row, content.last_row), row),
                (
                    area.column.is_some(),
                    (content.first_column - band.first_column, band.last_column - content.last_column),
                    (content.first_column, content.last_column),
                    column,
                ),
            ];
            for (bound_along, (before, after), (first, last), line) in axes {
                if !bound_along || before == after {
                    continue;
                }
                let penalty = (before - after).abs() as f64 * costs.grid_off_centre;
                let crowded = if before < after { first } else { last };
                let mut culprits: Vec<usize> =
                    container.all_nodes.iter().filter(|&&node| line[node] == crowded).map(|&node| graph.owner_of(node)).collect();
                culprits.sort_unstable();
                culprits.dedup();
                score.charge(Term::GridOffCentre, penalty, culprits, Vec::new());
            }
        }
    }
    // Content of a cell of a grid of columns along its band: up and down, the axis `gridOffCentre` leaves free there.
    // The content wants the start of its cell: it pays per empty slot above it, so the cells start on one top line, as
    // the columns of a table. The culprits stand on the last line of the content. A grid of rows pays nothing: along a lane the flow of its relations sets the place, and a wish there
    // would be a tax no layout escapes, or would turn an arrow against the flow.
    if costs.grid_along > 0.0 && !graph.grid_bindings.is_empty() {
        let bound = crate::flows::all_bound_rects(graph, genes);
        for (index, container) in graph.containers.iter().enumerate() {
            let Some(area) = container.area else { continue };
            let (content, band) = (container_slot_rect(graph, index, row, column), bound[index]);
            if area.row.is_some() || area.column.is_none() {
                continue;
            }
            let (off, far) = (content.first_row - band.first_row, content.last_row);
            if off == 0 {
                continue;
            }
            let penalty = off as f64 * costs.grid_along;
            let mut culprits: Vec<usize> =
                container.all_nodes.iter().filter(|&&node| row[node] == far).map(|&node| graph.owner_of(node)).collect();
            culprits.sort_unstable();
            culprits.dedup();
            score.charge(Term::GridAlong, penalty, culprits, Vec::new());
        }
    }
    // The weight of every row in `rows`, `size` and `sparseLine`, from the first row: 1, or the share of its height
    // the boxes use for a row that holds only covered slots.
    let row_weights = covered_row_weights(graph, slots, row);
    let weights_from = *row.iter().min().unwrap();
    let row_weight = |at: i32| row_weights[(at - weights_from) as usize];

    // Empty slots inside a frame.
    for (index, container) in graph.containers.iter().enumerate() {
        let rect = container_slot_rect(graph, index, row, column);
        let area =
            (rect.last_row - rect.first_row + 1) * (rect.last_column - rect.first_column + 1);
        let empty = area - container.all_nodes.len() as i32;
        if empty > 0 {
            let penalty = empty as f64 * costs.container_empty;
            score.charge(Term::ContainerEmpty, penalty, container.all_nodes.clone(), Vec::new()).containers = vec![index];
        }
    }

    // Sparse lines: empty slots of a column or a row that holds no node of a main relation, no flow item and no
    // node of a fan. Slots inside frames belong to containerEmpty.
    if costs.sparse_line > 0.0 {
        let mut anchored = vec![false; graph.nodes.len()];
        for edge in graph.edges.iter().filter(|edge| edge.primary) {
            anchored[edge.source] = true;
            anchored[edge.target] = true;
        }
        for fan in &graph.fans {
            anchored[fan.common_node] = true;
            // The ends of a fan stand in a line of their own by right, like its shared node.
            for &member in &fan.members {
                anchored[member] = true;
            }
        }
        for flow in &graph.flows {
            for &item in &flow.items {
                for node in crate::flows::item_nodes(graph, item) {
                    anchored[node] = true;
                }
            }
        }
        // A slot a tall node covers is a slot of that node: a line it anchors is anchored along its whole height.
        for node in 0..graph.real_nodes {
            for slot in graph.covered_slots(node) {
                anchored[slot] = anchored[node];
            }
        }
        let rects: Vec<_> = (0..graph.containers.len())
            .map(|index| container_slot_rect(graph, index, row, column))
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
            let empty: f64 = if vertical {
                (first_row..=last_row).filter(|&at| !taken(at, line)).map(row_weight).sum()
            } else {
                (first_column..=last_column).filter(|&at| !taken(line, at)).count() as f64 * row_weight(line)
            };
            let paid = empty - costs.sparse_line_free;
            if paid > 0.0 {
                score.charge(Term::SparseLine, paid * costs.sparse_line, nodes, Vec::new());
            }
        }
    }

    // Alignment of sibling frames — of one parent, or all top level: a border is on a line when the same border of some
    // sibling lies on it, wherever the sibling stands. The frame pays frame_align for each of its four borders that is
    // on no such line. Two frames of one extent side by side or one above the other share two borders; a size that
    // shares no border earns nothing.
    let frames = &slots.frame_rects;
    // The nodes of two containers: the culprits of a pair of frames.
    let pair_nodes = |a: usize, b: usize| -> Vec<usize> {
        graph.containers[a].all_nodes.iter().chain(&graph.containers[b].all_nodes).copied().collect()
    };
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
        let (penalty, nodes) = (off as f64 * costs.frame_align, graph.containers[frame.container].all_nodes.clone());
        score.charge(Term::FrameAlign, penalty, nodes, Vec::new()).containers = vec![frame.container];
    }
    // Flow containers off one line: neighbours side by side start on one row, one below the other — on one column.
    if costs.flow_line > 0.0 {
        for (first, second) in crate::flows::line_mismatches(graph, genes) {
            score.charge(Term::FlowLine, costs.flow_line, pair_nodes(first, second), Vec::new()).containers = vec![first, second];
        }
    }

    // Flow containers of different size: left to right — height, top to bottom — width, otherwise both.
    for (first, second, difference) in crate::flows::size_mismatches(graph, genes) {
        let penalty = difference as f64 * costs.flow_size;
        score.charge(Term::FlowSize, penalty, pair_nodes(first, second), Vec::new()).containers = vec![first, second];
    }

    // Gap between neighbouring flow items: empty slots along the axis and offset across it, gap squared.
    let (flow_gaps, row_gaps) = crate::flows::gaps(graph, genes);
    // The nodes and the containers of flow items: the culprits of a gap.
    let gap_culprits = |items: &[crate::flows::FlowItem]| -> (Vec<usize>, Vec<usize>) {
        let nodes = items.iter().flat_map(|&item| crate::flows::item_nodes(graph, item)).collect();
        let containers = items
            .iter()
            .filter_map(|item| match *item {
                crate::flows::FlowItem::Container(container) => Some(container),
                crate::flows::FlowItem::Node(_) => None,
            })
            .collect();
        (nodes, containers)
    };
    for (flow, first, second, gap) in flow_gaps {
        let (nodes, containers) = gap_culprits(&[graph.flows[flow].items[first], graph.flows[flow].items[second]]);
        score.charge(Term::FlowGap, (gap * gap) as f64 * costs.flow_gap, nodes, Vec::new()).containers = containers;
    }

    // Several pairs of one axis from one item to the items of a row of the cross axis are one
    // wish — the item next to the row and within its span —, one gap squared for the group.
    for row_gap in row_gaps.iter().filter(|row_gap| row_gap.gap > 0) {
        let items: Vec<crate::flows::FlowItem> = std::iter::once(row_gap.shared).chain(row_gap.row.iter().copied()).collect();
        let (nodes, containers) = gap_culprits(&items);
        let penalty = (row_gap.gap * row_gap.gap) as f64 * costs.flow_gap;
        score.charge(Term::FlowGap, penalty, nodes, Vec::new()).containers = containers;
    }

    // Sticking out: a tall node whose box reaches below the bottoms, or above the tops, of all other nodes pays per row
    // beyond them.
    if costs.stick_out > 0.0 {
        let last_row = |node: usize| row[node] + graph.span_of(node) - 1;
        for node in (0..graph.real_nodes).filter(|&node| graph.span_of(node) > 1) {
            let others = || (0..graph.real_nodes).filter(move |&other| other != node);
            let (Some(bottom), Some(top)) = (others().map(last_row).max(), others().map(|other| row[other]).min()) else {
                continue;
            };
            let rows = (last_row(node) - bottom).max(0) + (top - row[node]).max(0);
            if rows > 0 {
                score.charge(Term::StickOut, rows as f64 * costs.stick_out, vec![node], Vec::new());
            }
        }
    }

}

/// The terms of the size of a layout: the area the boxes, the frames and the routes take, rows and columns, added rails
/// and the excess space over the bound of the spec. `points` are the points of the routes, or of the rough routes of
/// the quick mode.
pub fn size_terms(
    graph: &DiagramGraph,
    genes: &Genes,
    slots: &SlotLayout,
    points: &[&[(i32, i32)]],
    settings: &ScoreSettings,
    score: &mut Score,
) {
    let costs = &settings.costs;
    let (row, column) = (&genes.row, &genes.column);
    let row_weights = covered_row_weights(graph, slots, row);
    // Size: occupied area in rails, number of columns and rows, added room.
    let extent = used_extent(slots, points.iter().copied());
    let area = extent.width * extent.height * costs.area;
    score.add(Term::Area, area);
    let columns_used = column.iter().max().unwrap() - column.iter().min().unwrap() + 1;
    // A row of covered slots alone counts by its weight.
    let rows_used: f64 = row_weights.iter().sum();
    // Every row costs per_row: a compact layout beats a tall one that only straightens a few arrows.
    if costs.per_row > 0.0 {
        score.add(Term::Rows, rows_used * costs.per_row);
    }
    let size_penalty = progressive_size_penalty(columns_used as f64, &costs.columns)
        + progressive_size_penalty(rows_used, &costs.rows);
    if size_penalty > 0.0 {
        score.add(Term::Size, size_penalty);
    }
    let added_rails = genes.total_extra_rails();
    let expansion = added_rails as f64 * costs.expansion;
    if added_rails > 0 {
        score.add(Term::Expansion, expansion);
    }
    // Excess space: area, rows and size above the lower bound of the spec, and added rails. The bound stays outside
    // the defects.
    let area_bound: f64 = slots
        .node_boxes
        .iter()
        .map(|node_box| (node_box.x1 - node_box.x0) * (node_box.y1 - node_box.y0))
        .sum::<f64>()
        * costs.area;
    let rows_part = if costs.per_row > 0.0 { rows_used * costs.per_row } else { 0.0 };
    // The bound counts slots: a tall node takes a slot in every row it covers. A row weighed below 1 holds no
    // node of the spec, so the rows of a whole weight hold them all: the bound counts those nodes alone.
    let weighed = row_weights.iter().any(|&weight| weight < 1.0);
    let lines_bound = lines_lower_bound(if weighed { graph.real_nodes } else { graph.nodes.len() }, costs);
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
        score.blame(DefectKind::ExcessSpace, penalty, nodes, Vec::new());
    }

}

/// One end of a band at a node, for the price of a band chain through it: the relation, the side of its port, the
/// port in rails and the relation's importance.
pub struct ChainEnd {
    pub edge: usize,
    pub side: Side,
    pub x: i32,
    pub y: i32,
    pub importance: f64,
}

/// The price of one band entering a node (`entry`) and one of its chain leaving it (`exit`): `band_chain_price` of their
/// sides and levels, times the smaller importance — a secondary band feeding a main chain pays as a secondary one —; none when the two are not bands of one look.
pub fn band_chain_pair(graph: &DiagramGraph, costs: &crate::settings::ScoreCosts, entry: &ChainEnd, exit: &ChainEnd) -> Option<f64> {
    (entry.edge != exit.edge && graph.band_chain(entry.edge, exit.edge)).then(|| {
        let rails = if side_axis(entry.side) == Axis::Right { entry.y - exit.y } else { entry.x - exit.x };
        costs.band_chain_price(entry.side, exit.side, rails) * entry.importance.min(exit.importance)
    })
}

/// The price of the band chains through one node: the bands of a look entering it (`ins`) and leaving it (`outs`). Each
/// band in pays for its best way on, or each band out for its best way in — the smaller of the two sums: a fan out of
/// the node, or a merge into it, pays for its straightest branch alone, and two chains through one node each pay.
pub fn band_chain_at(graph: &DiagramGraph, costs: &crate::settings::ScoreCosts, ins: &[ChainEnd], outs: &[ChainEnd]) -> f64 {
    let best = |prices: &mut dyn Iterator<Item = f64>| prices.fold(None, |least: Option<f64>, price| Some(least.map_or(price, |least| least.min(price))));
    // A band's way on (in) is read among the partners of the highest importance.
    let first = |band: &ChainEnd, partners: &[ChainEnd]| -> f64 {
        let chained = |other: &&ChainEnd| other.edge != band.edge && graph.band_chain(band.edge, other.edge);
        partners.iter().filter(chained).map(|other| other.importance).fold(0.0, f64::max)
    };
    let by_in: f64 = ins
        .iter()
        .filter_map(|entry| {
            let least = first(entry, outs);
            best(&mut outs.iter().filter(|exit| exit.importance >= least).filter_map(|exit| band_chain_pair(graph, costs, entry, exit)))
        })
        .sum();
    let by_out: f64 = outs
        .iter()
        .filter_map(|exit| {
            let least = first(exit, ins);
            best(&mut ins.iter().filter(|entry| entry.importance >= least).filter_map(|entry| band_chain_pair(graph, costs, entry, exit)))
        })
        .sum();
    by_in.min(by_out)
}

/// A turn of a line: the point and the directions in and out of it.
type Turn = ((i32, i32), (i32, i32), (i32, i32));

/// The price of a relation of an explicit fan off the port of its lines: the sign `port` of an explicit fan; for a
/// fan of bands, times the largest importance and `band_length_factor` of its bands — a second band trunk out of the
/// node. The router pays the same when it picks a port for a band of the fan.
pub fn fan_port_price(graph: &DiagramGraph, fan: &Fan, settings: &ScoreSettings) -> f64 {
    let weight = fan
        .edges
        .iter()
        .filter(|&&edge| graph.band(edge).is_some())
        .map(|&edge| settings.importance(graph, edge) * settings.band_length_factor)
        .fold(1.0, f64::max);
    settings.costs.signs.port.explicit * weight
}

/// The turn at the middle of three successive points of a line.
fn turn(points: &[(i32, i32)]) -> Turn {
    let direction = |from: (i32, i32), to: (i32, i32)| ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    (points[1], direction(points[0], points[1]), direction(points[1], points[2]))
}

/// The weight of every row from the first one placed to the last: 1 for a row with a node of the spec and an empty
/// row; for a row that holds only covered slots of tall nodes, above the last row
/// with a node of the spec, the share of its height — from the bottom of the slot above it to the bottom of its own
/// slot — the deepest of their boxes reaches into: the height compaction leaves of it. A slot is as high as the lowest
/// box of a node. A row below every node of the spec is a tall node sticking out: it stays whole, and `stickOut` adds
/// to it, as the model prices such a row.
fn covered_row_weights(graph: &DiagramGraph, slots: &SlotLayout, row: &[i32]) -> Vec<f64> {
    let (first_row, last_row) = (*row.iter().min().unwrap(), *row.iter().max().unwrap());
    let mut weights = vec![1.0; (last_row - first_row + 1) as usize];
    if graph.nodes.len() == graph.real_nodes {
        return weights;
    }
    let slot_height =
        slots.node_boxes.iter().map(|node_box| node_box.y1 - node_box.y0).fold(f64::INFINITY, f64::min);
    let last_real_row = row[..graph.real_nodes].iter().copied().max().unwrap_or(last_row);
    let mut reach: Vec<Option<f64>> = vec![None; weights.len()];
    let mut whole = vec![false; weights.len()];
    for node in 0..graph.nodes.len() {
        let at = (row[node] - first_row) as usize;
        if node < graph.real_nodes {
            whole[at] = true;
            continue;
        }
        let (bottom, line) = (slots.node_boxes[graph.owner_of(node)].y1, row[node] as usize);
        if line == 0 || line >= slots.row_starts.len() || row[node] >= last_real_row {
            whole[at] = true;
            continue;
        }
        let (above, start) = (slots.row_starts[line - 1] as f64, slots.row_starts[line] as f64);
        let share = ((bottom - above - slot_height) / (start - above)).clamp(0.0, 1.0);
        reach[at] = Some(reach[at].map_or(share, |other: f64| other.max(share)));
    }
    for at in 0..weights.len() {
        if let (false, Some(share)) = (whole[at], reach[at]) {
            weights[at] = share;
        }
    }
    weights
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

/// How many times a polyline crosses a frame border.
pub(crate) fn frame_crossings(points: &[(i32, i32)], frame: &FrameRect) -> usize {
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::slots::{DOWN, LEFT, RIGHT, UP};

    /// The score of a spec with every node in the given slot.
    fn scored(json: &str, slots: &[(i32, i32)]) -> (DiagramGraph, Score) {
        scored_with(json, slots, &crate::settings::Settings::for_tests())
    }

    /// The score under the given settings of a spec with every node of the spec in the given slot; a tall node takes
    /// the slots under it.
    fn scored_with(json: &str, slots: &[(i32, i32)], settings: &crate::settings::Settings) -> (DiagramGraph, Score) {
        scored_edited(json, slots, settings, |_| {})
    }

    /// The same with the genes edited before the score: avoided sides and the like.
    pub fn scored_edited(
        json: &str,
        slots: &[(i32, i32)],
        settings: &crate::settings::Settings,
        edit: impl Fn(&mut Genes),
    ) -> (DiagramGraph, Score) {
        let spec = crate::spec::tests::spec_from_json(json);
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = slots.iter().map(|slot| slot.0).collect();
        genes.column = slots.iter().map(|slot| slot.1).collect();
        graph.restore_covered(&mut genes);
        edit(&mut genes);
        let context = crate::evaluation::EvaluationContext::new(&graph, &sizes, settings);
        let score = crate::evaluation::evaluate(&context, &genes, None).score;
        (graph, score)
    }

    pub fn part(score: &Score, name: &str) -> f64 {
        score.parts.iter().find(|(part, _)| *part == name).map_or(0.0, |(_, value)| *value)
    }

    /// A lane stretched to the next one by an empty row under its node is off its centre by that row: the term and
    /// its defect name the node on the crowded side. The same lanes touching pay nothing, nor does a line across the
    /// shared border pay a frame crossing.
    #[test]
    fn content_off_the_centre_of_its_cell_pays_per_slot() {
        let lanes = r#"{"grid":{"rows":[{"id":"crew","label":"Crew"},{"id":"port","label":"Port"}]},
            "nodes":[{"id":"pilot","name":"Pilot","row":"crew"},{"id":"crane","name":"Crane","row":"port"}],
            "relations":[{"from":"pilot","to":"crane"}]}"#;
        let costs = crate::settings::Settings::for_tests().score.costs;
        let (graph, apart) = scored(lanes, &[(0, 0), (2, 0)]);
        assert_eq!(part(&apart, "gridOffCentre"), costs.grid_off_centre);
        let defect = apart.defects.iter().find(|defect| defect.kind == DefectKind::GridOffCentre).expect("a defect");
        assert_eq!(defect.nodes, [graph.nodes.iter().position(|node| node.id == "pilot").unwrap()]);
        let (_, touching) = scored(lanes, &[(0, 0), (1, 0)]);
        assert_eq!(part(&touching, "gridOffCentre"), 0.0);
        // Along a lane the flow sets the place: the content of the second lane a column right pays no `gridAlong`.
        let (_, along) = scored(lanes, &[(0, 0), (1, 1)]);
        assert_eq!(part(&along, "gridAlong"), 0.0);
        assert_eq!(part(&touching, "frameCrossing"), 0.0);
    }

    /// Two columns of a grid of columns, one node in the second: level with the bottom of the first column it is off
    /// the top by one slot, and the defect names it; level with the top it pays nothing. At 0 the term is gone.
    #[test]
    fn content_along_a_column_of_the_grid_pays_per_slot() {
        let columns = r#"{"grid":{"columns":[{"id":"hold","label":"Hold"},{"id":"deck","label":"Deck"}]},
            "nodes":[{"id":"crate","name":"Crate","column":"hold"},{"id":"cask","name":"Cask","column":"hold"},
            {"id":"winch","name":"Winch","column":"deck"}],
            "relations":[{"from":"crate","to":"winch"}]}"#;
        let mut settings = crate::settings::Settings::for_tests();
        let price = settings.score.costs.grid_along;
        assert!(price > 0.0);
        let (graph, below) = scored_with(columns, &[(0, 0), (1, 0), (1, 1)], &settings);
        assert_eq!(part(&below, "gridAlong"), price);
        let defect = below.defects.iter().find(|defect| defect.kind == DefectKind::GridOffCentre).expect("a defect");
        assert_eq!(defect.nodes, [graph.nodes.iter().position(|node| node.id == "winch").unwrap()]);
        let (_, level) = scored_with(columns, &[(0, 0), (1, 0), (0, 1)], &settings);
        assert_eq!(part(&level, "gridAlong"), 0.0);
        settings.score.costs.grid_along = 0.0;
        let (_, free) = scored_with(columns, &[(0, 0), (1, 0), (1, 1)], &settings);
        assert_eq!(part(&free, "gridAlong"), 0.0);
    }

    /// A row between rows of nodes that holds only the covered slot of a tall node counts by the share of it the box
    /// uses: above none and below a whole row in `rows`. A row with a node of its own beside the covered slot counts
    /// whole, and so does the covered row of a node that sticks out below every other.
    #[test]
    fn a_row_of_covered_slots_alone_counts_by_its_drawn_height() {
        let spec = with_one_tall_node();
        let settings = crate::settings::Settings::for_tests();
        let per_row = settings.score.costs.per_row;
        // Six docks in the first row beside the tall node, the last dock two rows lower: the second row holds the
        // covered slot alone.
        let between: Vec<(i32, i32)> = (0..6).map(|index| (0, index + 1)).chain([(2, 1), (0, 0)]).collect();
        let (_, weighed) = scored_with(&spec, &between, &settings);
        assert!(2.0 * per_row < part(&weighed, "rows") && part(&weighed, "rows") < 3.0 * per_row);
        // The last dock right under the others: the second row holds a node of its own.
        let beside: Vec<(i32, i32)> = (0..6).map(|index| (0, index + 1)).chain([(1, 1), (0, 0)]).collect();
        let (_, whole) = scored_with(&spec, &beside, &settings);
        assert_eq!(part(&whole, "rows"), 2.0 * per_row);
        // Every dock in the first row: the tall node sticks out, its covered row stays whole.
        let below: Vec<(i32, i32)> = (0..7).map(|index| (0, index + 1)).chain([(0, 0)]).collect();
        let (_, sticking) = scored_with(&spec, &below, &settings);
        assert_eq!(part(&sticking, "rows"), 2.0 * per_row);
    }

    /// The price of a row of sticking out in the tests below.
    const STICK_OUT: f64 = 7.0;

    /// Seven plain nodes and one tagged node, the last: the tagged node is rare, so it takes two slots.
    fn with_one_tall_node() -> String {
        let mut nodes: Vec<String> = (0..7).map(|index| format!(r#"{{"id":"p{index}","name":"Dock {index}"}}"#)).collect();
        nodes.push(r#"{"id":"tall","name":"Quay","description":"berths ships","technology":"Rust","tags":["pub"]}"#.into());
        format!(r#"{{"tags":[{{"id":"pub","label":"public"}}],"nodes":[{}]}}"#, nodes.join(","))
    }

    /// A tall node whose last row lies two rows below the last row of every other node pays two rows; level with a
    /// node of its last row, it pays nothing. At the old price, 0, it pays nothing either.
    #[test]
    fn a_tall_node_sticking_out_pays_per_row() {
        let spec = with_one_tall_node();
        let mut settings = crate::settings::Settings::for_tests();
        settings.score.costs.stick_out = STICK_OUT;
        let row_of_seven = |tall: (i32, i32)| (0..7).map(|column| (0, column)).chain([tall]).collect::<Vec<_>>();
        let (graph, below) = scored_with(&spec, &row_of_seven((1, 0)), &settings);
        let tall = graph.nodes.iter().position(|node| node.id == "tall").unwrap();
        assert_eq!(graph.span_of(tall), 2, "the tagged node takes two slots");
        assert_eq!(part(&below, "stickOut"), 2.0 * STICK_OUT);
        let defect = below.defects.iter().find(|defect| defect.kind == DefectKind::StickOut).expect("a defect");
        assert_eq!((defect.penalty, defect.nodes.as_slice()), (2.0 * STICK_OUT, [tall].as_slice()));
        let mut level = row_of_seven((0, 7));
        level[6] = (1, 6);
        let (_, level) = scored_with(&spec, &level, &settings);
        assert_eq!(part(&level, "stickOut"), 0.0);
        let (_, free) = scored_with(&spec, &row_of_seven((1, 0)), &crate::settings::Settings::for_tests_without_fan_keys());
        assert_eq!(part(&free, "stickOut"), 0.0);
    }

    /// A chain of two main bands of one look, a → m → b, scored with every node in the given slot, with the graph a
    /// drawing builds: looks, bands and their chains.
    fn chain_scored(slots: &[(i32, i32)], settings: &crate::settings::Settings) -> Score {
        band_scored(
            r#"{"types":{"flow":{"legend":"Flow","band":12}},
               "nodes":[{"id":"a","name":"Alpha"},{"id":"m","name":"Mill"},{"id":"b","name":"Beta"}],
               "relations":[{"from":"a","to":"m","type":"flow","role":"main"},{"from":"m","to":"b","type":"flow","role":"main"}]}"#,
            slots,
            settings,
        )
        .1
    }

    /// A spec with bands scored with every node in the given slot, with the graph a drawing builds.
    fn band_scored(json: &str, slots: &[(i32, i32)], settings: &crate::settings::Settings) -> (DiagramGraph, Score) {
        let spec = crate::spec::tests::spec_from_json(json);
        let mut settings = settings.clone();
        settings.render.node_types =
            crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        graph.line_keys = crate::looks::line_keys(&spec, &settings.render.node_types);
        graph.separate_incompatible(&graph.line_keys.clone());
        graph.band_rails = crate::looks::band_rails(&spec, &settings.render.node_types, settings.sizes.rail_pixels);
        graph.link_band_chains();
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = slots.iter().map(|slot| slot.0).collect();
        genes.column = slots.iter().map(|slot| slot.1).collect();
        let context = crate::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let score = crate::evaluation::evaluate(&context, &genes, None).score;
        (graph, score)
    }

    /// A fan of three main bands from a hub over the middle of a row of its ends.
    const BAND_FAN: &str = r#"{"types":{"flow":{"legend":"Flow","band":12}},"fans":[{"id":"out"}],
        "nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "relations":[{"from":"hub","to":"a","fan":"out","type":"flow","role":"main"},
                     {"from":"hub","to":"b","fan":"out","type":"flow","role":"main"},
                     {"from":"hub","to":"c","fan":"out","type":"flow","role":"main"}]}"#;
    const BAND_FAN_SLOTS: [(i32, i32); 4] = [(0, 1), (2, 0), (2, 1), (2, 2)];

    /// A relation of a fan of main bands off the port of its lines costs the sign `port` times the importance and
    /// `band_length_factor`; of a fan of lines, the sign `port`.
    #[test]
    fn an_extra_port_of_a_band_fan_weighs_as_a_band() {
        let settings = crate::settings::Settings::for_tests();
        let score = &settings.score;
        let (bands, _) = band_scored(BAND_FAN, &BAND_FAN_SLOTS, &settings);
        let weighted = score.costs.signs.port.explicit * score.primary_multiplier * score.band_length_factor;
        assert_eq!(fan_port_price(&bands, &bands.fans[0], score), weighted);
        let lines_json = BAND_FAN.replace(r#","type":"flow""#, "");
        let (lines, _) = band_scored(&lines_json, &BAND_FAN_SLOTS, &settings);
        assert_eq!(fan_port_price(&lines, &lines.fans[0], score), score.costs.signs.port.explicit);
    }

    /// A band chain straight through a node pays nothing; turning there it pays a turn, times the importance of a main
    /// relation, with a defect naming the node; at the old prices, 0, it pays nothing.
    #[test]
    fn a_band_chain_pays_for_a_turn() {
        let settings = crate::settings::Settings::for_tests();
        let costs = &settings.score.costs;
        assert_eq!(part(&chain_scored(&[(0, 0), (0, 1), (0, 2)], &settings), "bandChain"), 0.0);
        let turning = chain_scored(&[(0, 0), (0, 1), (1, 1)], &settings);
        assert_eq!(part(&turning, "bandChain"), costs.band_turn * settings.score.primary_multiplier);
        let defect = turning.defects.iter().find(|defect| defect.kind == DefectKind::BandChain).expect("a defect");
        assert_eq!((defect.nodes[0], defect.edges.len()), (1, 2));
        let off = crate::settings::Settings::for_tests_without_fan_keys();
        assert_eq!(part(&chain_scored(&[(0, 0), (0, 1), (1, 1)], &off), "bandChain"), 0.0);
    }


    /// A fan of three relations: out of the hub, or into it with its first end in a frame of its own, so the fan is no
    /// block and its relations are routed one by one.
    const FAN_OUT: &str = r#"{"fans":[{"id":"out"}],
        "nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "relations":[{"from":"hub","to":"a","fan":"out"},{"from":"hub","to":"b","fan":"out"},
                     {"from":"hub","to":"c","fan":"out"}]}"#;
    const FAN_IN: &str = r#"{"fans":[{"id":"in"}],"containers":[{"id":"yard","name":"Yard","contains":["a"]}],
        "nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "relations":[{"from":"a","to":"hub","fan":"in"},{"from":"b","to":"hub","fan":"in"},
                     {"from":"c","to":"hub","fan":"in"}]}"#;
    /// The ends down one column left of the hub, the hub level with the middle one.
    const ENDS_LEFT: [(i32, i32); 4] = [(1, 2), (0, 0), (1, 0), (2, 0)];


    /// Every relation of the fan into the hub may not enter it by these sides.
    fn hub_entered_not_by(sides: &[usize]) -> impl Fn(&mut Genes) + Copy + '_ {
        move |genes: &mut Genes| {
            for edge in 0..3 {
                genes.avoided_sides.insert(edge, crate::genes::AvoidedSides { outgoing: Vec::new(), incoming: sides.to_vec() });
            }
        }
    }

    /// Lines into the hub entered by its bottom only share their last piece and draw one arrow up: it is paid once.
    #[test]
    fn a_shared_entry_arrow_pays_once() {
        let settings = crate::settings::Settings::for_tests_without_fan_keys();
        let (_, score) = scored_edited(FAN_IN, &ENDS_LEFT, &settings, hub_entered_not_by(&[RIGHT, LEFT, UP]));
        assert_eq!(part(&score, "arrow"), settings.score.costs.arrow_up, "{}", score.summary());
    }

    /// The prices of the sign `port` and of the shape of a fan in the test below.
    const FAN_PORT: f64 = 9.0;
    const FAN_SHAPE: f64 = 31.0;

    /// An explicit fan is judged as a bundle. A split fan whose genes forbid its lines different sides of the hub keeps
    /// them at one port, so no relation pays the sign `port`; the fan, off its shape, pays `shape` once, in its
    /// one defect `fan`. A fan of the shape pays nothing, and so does any fan at no price.
    #[test]
    fn a_fan_off_its_shape_pays_its_signs_and_the_shape_once() {
        let loose = FAN_OUT.replacen(r#""nodes""#, r#""containers":[{"id":"yard","name":"Yard","contains":["a"]}],"nodes""#, 1);
        let slots = [(1, 0), (0, 3), (1, 3), (2, 3)];
        let mut settings = crate::settings::Settings::for_tests_without_fan_keys();
        // Split, the fan is routed relation by relation, not as one tree; each relation may leave the hub by one side.
        let split = |genes: &mut Genes| {
            genes.split_fans = vec![0];
            for (edge, sides) in [[RIGHT, DOWN, LEFT], [UP, DOWN, LEFT], [RIGHT, UP, LEFT]].into_iter().enumerate() {
                genes.avoided_sides.insert(edge, crate::genes::AvoidedSides { outgoing: sides.to_vec(), incoming: Vec::new() });
            }
        };
        let signs = |score: &Score| (part(score, "bundle"), part(score, "bundleSigns"));
        let (_, old) = scored_edited(&loose, &slots, &settings, split);
        assert_eq!(signs(&old), (0.0, 0.0));
        (settings.score.costs.signs.port.explicit, settings.score.costs.signs.shape) = (FAN_PORT, FAN_SHAPE);
        let (_, new) = scored_edited(&loose, &slots, &settings, split);
        // The split members still leave by one port: lines drawn alike out of one side are one bundle, whatever
        // sides the genes forbid them; only the shape is charged.
        assert_eq!(signs(&new), (0.0, FAN_SHAPE), "{}", new.summary());
        let fan = |score: &Score| score.defects.iter().filter(|defect| defect.kind == DefectKind::Fan).map(|defect| defect.penalty).sum::<f64>();
        assert_eq!(fan(&new), fan(&old) + FAN_SHAPE);
        assert!(new.defects.iter().all(|defect| !matches!(defect.kind, DefectKind::Bundle(_))), "one defect, the fan's");
        let (_, block) = scored_edited(FAN_OUT, &slots, &settings, |_| {});
        assert_eq!(signs(&block), (0.0, 0.0), "{}", block.summary());
    }

    /// The junction term of a spec at its slots; `routing` — the routing order and seed that lay the lines into the
    /// shape a test needs, none — those of the initial placement.
    fn junction(json: &str, slots: &[(i32, i32)], routing: Option<(crate::genes::RoutingOrder, u32)>) -> f64 {
        let settings = crate::settings::Settings::for_tests();
        let edit = |genes: &mut Genes| {
            if let Some((order, seed)) = routing {
                (genes.routing_order, genes.routing_seed) = (order, seed);
            }
        };
        part(&scored_edited(json, slots, &settings, edit).1, "junction")
    }

    /// Three lines merge into the left side of A at one point: the main one straight from B on the left, one down from
    /// C above, one up from D below; A's top and bottom are taken by its own lines out. Lines come from all four sides
    /// and two turn, yet all of them go on as one line: a merge reads at once, and it is free.
    #[test]
    fn a_merge_from_four_sides_is_no_junction() {
        let merge = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},
            {"id":"x","name":"X"},{"id":"y","name":"Y"}],
            "relations":[{"from":"b","to":"a","role":"main"},{"from":"c","to":"a"},{"from":"d","to":"a"},
            {"from":"a","to":"x"},{"from":"a","to":"y"}]}"#;
        assert_eq!(junction(merge, &[(1, 1), (1, 0), (0, 0), (2, 0), (0, 1), (2, 1)], None), 0.0);
    }

    /// Three lines leave A's right side as one line and split at one point: the main one on straight to B, one up to
    /// C, one down to D. A fork alone is free.
    #[test]
    fn a_fork_is_no_junction() {
        let fork = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},
            {"id":"x","name":"X"},{"id":"y","name":"Y"}],
            "relations":[{"from":"a","to":"b","role":"main"},{"from":"a","to":"c"},{"from":"a","to":"d"},
            {"from":"x","to":"a"},{"from":"y","to":"a"}]}"#;
        assert_eq!(junction(fork, &[(1, 0), (1, 1), (0, 1), (2, 1), (0, 0), (2, 0)], None), 0.0);
    }

    /// Q's two lines leave its top as one line. At the main line P → T one turns right and merges into it, the other
    /// goes on straight up to U across it: a crossing and a turn at one point, a junction. The main line weighs the
    /// charge.
    #[test]
    fn a_crossing_with_a_turn_is_a_junction() {
        let crossroad = r#"{"nodes":[{"id":"p","name":"P"},{"id":"q","name":"Q"},{"id":"t","name":"T"},{"id":"u","name":"U"},
            {"id":"r","name":"R"}],
            "relations":[{"from":"p","to":"t","role":"main"},{"from":"q","to":"t"},{"from":"q","to":"u"},
            {"from":"r","to":"q"}]}"#;
        let mut settings = crate::settings::Settings::for_tests();
        // Q, the node of most lines, routed first by the routing genes: its two lines take its top port together.
        settings.search.gene_free_routing = false;
        let routing = |genes: &mut Genes| (genes.routing_order, genes.routing_seed) = (crate::genes::RoutingOrder::DegreeFirst, 1);
        let charge = settings.score.costs.junction * settings.score.primary_multiplier;
        assert_eq!(part(&scored_edited(crossroad, &[(1, 0), (2, 1), (1, 2), (0, 1), (2, 2)], &settings, routing).1, "junction"), charge);
    }

    /// The rule itself, line by line: each line is the two sides it takes at the point, 0 right, 1 down, 2 left, 3 up.
    #[test]
    fn a_crossroads_needs_a_crossing_and_a_turn() {
        use crate::router::crossroads;
        // A merge from all four sides into the top, as below a port: free.
        assert!(!crossroads(&[[1, 3], [2, 3], [0, 3]]));
        // A fork from the left: on straight, up, down.
        assert!(!crossroads(&[[2, 0], [2, 3], [2, 1]]));
        // A plain crossing: nothing turns there.
        assert!(!crossroads(&[[2, 0], [1, 3]]));
        // A line straight up across a line from the left, and a third that turns from below to the right.
        assert!(crossroads(&[[2, 0], [1, 3], [1, 0]]));
        // Two turns touching at the point, left to up and right to down: they share no side.
        assert!(crossroads(&[[2, 3], [0, 1]]));
    }
}
