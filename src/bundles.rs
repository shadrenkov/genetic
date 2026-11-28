//! Bundles: the lines of one port of a node, and the fan as their shape.
//!
//! A bundle is the lines of one port of a node and the tree of what they share: the trunk all of them run from the
//! port to the first fork, and past a fork the branches, down to the leaf of each relation alone. The node on the side
//! of "one" is the shared node, the nodes on the side of "many" are the ends. A bundle is explicit — a fan, asked for
//! by `fan` of the spec, its relations held by the graph — or gathered: the relations of one node the slots send
//! beyond one side of it. Of the relations of either the routes gather the lines of one port into one side of the
//! ends (`Bundle`, `Bundles`, built once from the routes of a candidate). Both are judged by one list of signs — one
//! port, one side, one trunk, no crossing, one line, side by side, facing the shared node (`Signs`, `signs`) —, each
//! read by one rule and priced by the score from the table `score.costs.signs`. The fan is the shape that keeps them.
//!
//! An explicit fan whose ends stand in a column or a row side by side is routed as a block, in one operation: shared
//! node → trunk → spine along the ends → leaf into each end's port on the side facing the shared node. The spine is
//! the line of the fan's forks along its ends; it keeps an offset from them: a straight piece at the port, or, if the
//! fan relations have their own labels, the length of the longest label so it fits on the leaf. A split fan (gene
//! split_fans) is plain relations: the ends move one by one, the score penalises splitting. A loose fan (gene
//! loose_fans) is no block either: the ends move one by one, and the fan is routed as one tree.

use crate::genes::Genes;
use crate::graph::{DiagramGraph, FanDirection};
use crate::hashing::{HashMap, HashSet};
use crate::router::Route;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::slots::{Axis, DOWN, LEFT, OPPOSITE_SIDE, Port, RIGHT, Side, UP};
use std::collections::BTreeMap;


/// The fewest relations of a bundle, and the fewest lines the routes gather as one.
const MIN_BUNDLE: usize = 2;

/// A sign of the shape of a fan a bundle may break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BundleSign {
    /// A relation of the bundle leaves (enters) the shared node by another port than its lines.
    Port,
    /// A relation of the bundle enters (leaves) its end from another side than its lines.
    Side,
    /// The lines of the bundle share no trunk.
    Trunk,
    /// Two lines of the bundle cross.
    Crossing,
    /// The ends stand off one row or column.
    Line,
    /// Empty slots among the ends.
    Gap,
    /// The shared node stands along the line of the ends, or off its middle, rather than opposite it.
    Facing,
}

impl BundleSign {
    pub fn name(self) -> &'static str {
        match self {
            BundleSign::Port => "port",
            BundleSign::Side => "side",
            BundleSign::Trunk => "trunk",
            BundleSign::Crossing => "crossing",
            BundleSign::Line => "line",
            BundleSign::Gap => "gap",
            BundleSign::Facing => "facing",
        }
    }
}

/// A bundle: its relations and, of them, the lines that run as one. Explicit — the relations of a fan of the spec;
/// gathered — the relations of one node in one direction whose other ends lie beyond one side of it, those of an
/// explicit fan left out.
#[derive(Debug, Clone)]
pub struct Bundle {
    /// The shared node.
    pub node: usize,
    pub outgoing: bool,
    /// The side of the shared node the other ends lie beyond; None — an explicit fan, whose ends stand anywhere.
    pub side: Option<Side>,
    /// The explicit fan the bundle is, by its index in the graph; None — the routes gathered it.
    pub explicit: Option<usize>,
    /// Its relations, two or more, in relation order.
    pub relations: Vec<usize>,
    /// Its lines; None — no relation of it is routed.
    pub lines: Option<Lines>,
}

/// The lines of a bundle: the largest part of its relations that leaves (enters) the shared node by one port and
/// enters (leaves) its ends from one side. One line alone gathers nothing: see `Bundle::gathered`.
#[derive(Debug, Clone)]
pub struct Lines {
    /// In relation order.
    pub edges: Vec<usize>,
    /// The port of the shared node: the lines of a multiport — relations of other looks at one port — share it.
    pub port: usize,
    /// The side of the shared node the port is on.
    pub port_side: Side,
    /// The side of the ends the lines enter (leave) them by.
    pub end_side: Side,
}

impl Bundle {
    /// The other end of a relation of the bundle.
    pub fn end_of(&self, graph: &DiagramGraph, edge: usize) -> usize {
        let edge = &graph.edges[edge];
        if self.outgoing { edge.target } else { edge.source }
    }

    /// Its lines when the routes gathered any: two or more.
    pub fn gathered(&self) -> Option<&Lines> {
        self.lines.as_ref().filter(|lines| lines.edges.len() >= MIN_BUNDLE)
    }

    /// Relations outside its lines: `size − max(lines, 1)`. A bundle without a routed relation keeps one relation as
    /// if it were its line, so a lone line is never a fault of its own.
    pub fn out(&self) -> usize {
        self.relations.len() - self.lines.as_ref().map_or(0, |lines| lines.edges.len()).max(1)
    }
}

/// The bundles of a routed candidate, built once from its routes: the list, in the order of node, direction and
/// side, and the group every relation shares its pieces by.
pub struct Bundles {
    pub list: Vec<Bundle>,
    /// By relation of a gathered bundle: the line group of the lowest relation of the bundles joined to it.
    shared: HashMap<usize, u32>,
}

impl Bundles {
    /// A relation in two gathered bundles — one at each of its ends — joins them into one group.
    pub fn gather(graph: &DiagramGraph, row: &[i32], column: &[i32], routes: &[Option<Route>], ports: &[Port], fan_ends: bool) -> Bundles {
        let list: Vec<Bundle> = relations(graph, row, column, routes, fan_ends)
            .into_iter()
            .map(|mut bundle| {
                bundle.lines = largest_part(graph, &bundle, routes, ports);
                bundle
            })
            .collect();
        let mut shared: HashMap<usize, u32> = HashMap::default();
        // An explicit fan shares by its trunk group: the graph holds it.
        let gathered = || list.iter().filter(|bundle| bundle.explicit.is_none()).filter_map(Bundle::gathered);
        if gathered().next().is_some() {
            let mut joined: Vec<usize> = (0..graph.edges.len()).collect();
            let first = |joined: &[usize], mut edge: usize| {
                while joined[edge] != edge {
                    edge = joined[edge];
                }
                edge
            };
            for lines in gathered() {
                for pair in lines.edges.windows(2) {
                    let (a, b) = (first(&joined, pair[0]), first(&joined, pair[1]));
                    joined[a.max(b)] = a.min(b);
                }
            }
            for lines in gathered() {
                for &edge in &lines.edges {
                    shared.insert(edge, graph.edges[first(&joined, edge)].group);
                }
            }
        }
        Bundles { list, shared }
    }

    /// The group whose pieces a relation of line group `group` shares, so that the lines of one bundle pay what they
    /// share once: its gathered bundle's, else its trunk group — its own, or the whole fan's for an explicit fan of
    /// several looks, whose lines run one trunk side by side.
    pub fn shared(&self, graph: &DiagramGraph, edge: usize, group: u32) -> u32 {
        self.shared.get(&edge).copied().unwrap_or(graph.trunk_of(group))
    }
}

/// The measures of the signs of a bundle, gathered or explicit: zero where the sign is kept.
#[derive(Debug, Clone, Copy, Default)]
pub struct Signs {
    /// One line: the smaller of the spans of the ends' rows and columns.
    pub line: i32,
    /// Side by side: empty slots among the ends along their line.
    pub gap: i32,
    /// Facing the shared node, for ends in one line: slots by which it stands beyond the ends along their line…
    pub comb: f64,
    /// …and its offset from their middle…
    pub center: f64,
    /// …of which half a slot is no fault when the slots allow no less: a shared node of one row facing two ends.
    pub center_floor: f64,
    /// One trunk: the lines share less than `1 − fan_trunk_ratio` of their length.
    pub no_trunk: bool,
    /// No crossing: crossings among the lines.
    pub crossings: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct FanBlockGeometry {
    /// Target side facing the shared node.
    pub facing_side: Side,
    /// Spine offset from the targets in rails.
    pub spine_offset: i32,
}

/// Fan blocks of a candidate and the room their spines need in corridors.
pub struct FanPlan {
    pub blocks: BTreeMap<usize, FanBlockGeometry>,
    /// By axis: the rails the spines need in the corridors between columns and between rows.
    pub corridor_rails: [HashMap<i32, i32>; 2],
}

/// The relations of every bundle of the layout. First the explicit fans of two relations or more, in their order.
/// Then the gathered bundles, in the order of node, direction and side: the relations of one node
/// in one direction whose other ends lie beyond one side of it, two or more, those of an explicit fan left out. The
/// ends that stand diagonal to the node on one corner of it lie beyond two sides and join, all together, the one of
/// the two that more of the node's other ends in that direction lie straight beyond — the relations of a bundle are a
/// matter of the slots, so moving one end a column does not drop it from its bundle. When both sides hold as many,
/// they join the side more of their routes take, the one across on a tie. With `fan_ends` the ends of the node's
/// explicit fans that lie straight beyond a side count there too: they form no gathered bundle, but a diagonal line
/// that leaves by a fan's port is no stray of the other side. The lines are not read yet.
fn relations(graph: &DiagramGraph, row: &[i32], column: &[i32], routes: &[Option<Route>], fan_ends: bool) -> Vec<Bundle> {
    let mut groups: BTreeMap<(usize, bool, usize), Vec<usize>> = BTreeMap::new();
    // The diagonal ends by node, direction and corner: (relation, the side its route takes at the node).
    let mut diagonal: BTreeMap<(usize, bool, usize, usize), Vec<(usize, Option<usize>)>> = BTreeMap::new();
    // The ends of a node's explicit fans straight beyond a side, by node, direction and side.
    let mut fans: BTreeMap<(usize, bool, usize), usize> = BTreeMap::new();
    for (index, edge) in graph.edges.iter().enumerate() {
        if edge.source == edge.target {
            continue;
        }
        if let Some(fan) = edge.fan.map(|fan| &graph.fans[fan]) {
            let outgoing = fan.direction == FanDirection::Outgoing;
            let end = if outgoing { edge.target } else { edge.source };
            if let (true, Some((side, None))) = (fan_ends, sides_toward(graph, row, column, fan.common_node, end)) {
                *fans.entry((fan.common_node, outgoing, side)).or_default() += 1;
            }
            continue;
        }
        for outgoing in [true, false] {
            let (node, other) = if outgoing { (edge.source, edge.target) } else { (edge.target, edge.source) };
            match sides_toward(graph, row, column, node, other) {
                Some((side, None)) => groups.entry((node, outgoing, side)).or_default().push(index),
                Some((across, Some(vertical))) => {
                    let route_side =
                        routes[index].as_ref().map(|route| if outgoing { route.source_side } else { route.target_side });
                    diagonal.entry((node, outgoing, across, vertical)).or_default().push((index, route_side));
                }
                None => {}
            }
        }
    }
    let straight = |groups: &BTreeMap<(usize, bool, usize), Vec<usize>>, key| {
        groups.get(&key).map_or(0, Vec::len) + fans.get(&key).copied().unwrap_or(0)
    };
    for ((node, outgoing, across, vertical), ends) in diagonal {
        let (by_across, by_vertical) = (straight(&groups, (node, outgoing, across)), straight(&groups, (node, outgoing, vertical)));
        let routed_vertical = ends.iter().filter(|(_, route_side)| *route_side == Some(vertical)).count();
        let routed_across = ends.iter().filter(|(_, route_side)| *route_side == Some(across)).count();
        let side = match by_across.cmp(&by_vertical) {
            std::cmp::Ordering::Greater => across,
            std::cmp::Ordering::Less => vertical,
            std::cmp::Ordering::Equal if routed_vertical > routed_across => vertical,
            std::cmp::Ordering::Equal => across,
        };
        groups.entry((node, outgoing, side)).or_default().extend(ends.iter().map(|(index, _)| *index));
    }
    let explicit = graph.fans.iter().enumerate().filter(|(_, fan)| fan.edges.len() >= MIN_BUNDLE).map(|(index, fan)| Bundle {
        node: fan.common_node,
        outgoing: fan.direction == FanDirection::Outgoing,
        side: None,
        explicit: Some(index),
        relations: fan.edges.clone(),
        lines: None,
    });
    let gathered = groups.into_iter().filter(|(_, edges)| edges.len() >= MIN_BUNDLE).map(|((node, outgoing, side), mut relations)| {
        relations.sort_unstable();
        Bundle { node, outgoing, side: Some(side), explicit: None, relations, lines: None }
    });
    explicit.chain(gathered).collect()
}

/// The mates of every relation in the gathered bundles the slots make, for the router: at its source, the other
/// relations of the bundle it leaves the source in; at its target, of the bundle it enters the target in. Read before
/// any route, so a diagonal end joins by the counts alone, the side across on a tie; `fan_ends` as in `relations`.
pub fn mates(graph: &DiagramGraph, row: &[i32], column: &[i32], fan_ends: bool) -> Vec<[Vec<usize>; 2]> {
    let mut mates: Vec<[Vec<usize>; 2]> = vec![[Vec::new(), Vec::new()]; graph.edges.len()];
    for bundle in relations(graph, row, column, &vec![None; graph.edges.len()], fan_ends).into_iter().filter(|bundle| bundle.explicit.is_none()) {
        let at = if bundle.outgoing { 0 } else { 1 };
        for &edge in &bundle.relations {
            mates[edge][at] = bundle.relations.iter().copied().filter(|&other| other != edge).collect();
        }
    }
    mates
}

/// The largest part of the relations of a bundle with one port of the shared node and one side of the ends. Ties: the
/// part whose port is on the bundle's side nearest the middle of that side, then the part of the lower relation.
/// None — no relation of the bundle is routed.
fn largest_part(graph: &DiagramGraph, bundle: &Bundle, routes: &[Option<Route>], ports: &[Port]) -> Option<Lines> {
    let mut parts: Vec<Lines> = Vec::new();
    for &edge in &bundle.relations {
        let Some(route) = &routes[edge] else { continue };
        let (port, port_side, end_side) = if bundle.outgoing {
            (route.source_port, route.source_side, route.target_side)
        } else {
            (route.target_port, route.target_side, route.source_side)
        };
        let same = |part: &Lines| one_port(graph, ports, part.port, port);
        match parts.iter_mut().find(|part| same(part) && part.end_side == end_side) {
            Some(part) => part.edges.push(edge),
            None => parts.push(Lines { edges: vec![edge], port, port_side, end_side }),
        }
    }
    // Off the middle of the bundle's side, doubled to stay in whole rails; a port on another side ranks after.
    let off_middle = |part: &Lines| -> (bool, i32) {
        let port = &ports[part.port];
        let offsets = ports.iter().filter(|other| other.node == port.node && other.side == port.side).map(|other| other.offset);
        let (low, high) = offsets.fold((i32::MAX, i32::MIN), |(low, high), offset| (low.min(offset), high.max(offset)));
        (Some(part.port_side) != bundle.side, (2 * port.offset - low - high).abs())
    };
    parts.into_iter().min_by_key(|part| (std::cmp::Reverse(part.edges.len()), off_middle(part), part.edges[0]))
}

/// The distinct segments and the summed length, in crossings, of some routed lines: the measure the sign of one
/// trunk is read from.
pub fn trunk_measure(routes: &[Option<Route>], edges: &[usize]) -> (usize, usize) {
    // Sorted, not hashed: the measure is taken for every bundle of every candidate.
    let mut segments: Vec<usize> = Vec::new();
    let mut total = 0;
    for route in edges.iter().filter_map(|&edge| routes[edge].as_ref()) {
        segments.extend(route.crossings.windows(2).map(|pair| segment_key(pair[0], pair[1])));
        total += route.length;
    }
    segments.sort_unstable();
    segments.dedup();
    (segments.len(), total)
}

/// The key of the segment between two neighbouring crossings: the lower crossing and whether the segment runs down.
pub fn segment_key(from: usize, to: usize) -> usize {
    from.min(to) * 2 + usize::from(from.abs_diff(to) != 1)
}

/// The trunk of some lines on the grid: how many leading crossings all the paths share — each path walked from the
/// port the lines share. Two crossings or more make a piece.
pub fn trunk_length<'a>(mut paths: impl Iterator<Item = &'a [usize]> + Clone) -> usize {
    let Some(first) = paths.next() else { return 0 };
    (0..first.len()).take_while(|&index| paths.clone().all(|path| path.get(index) == Some(&first[index]))).count()
}

/// The signs of the lines from the shared node `node` to `ends` (distinct): the line, the gap and the facing by the
/// slots; the trunk from `trunk` — `trunk_measure` of the lines, None for no measure; the crossings as counted by the
/// score.
#[allow(clippy::too_many_arguments)]
pub fn signs(
    graph: &DiagramGraph,
    node: usize,
    ends: &[usize],
    row: &[i32],
    column: &[i32],
    trunk: Option<(usize, usize)>,
    trunk_ratio: f64,
    crossings: usize,
) -> Signs {
    let rows: Vec<i32> = ends.iter().map(|&end| row[end]).collect();
    let columns: Vec<i32> = ends.iter().map(|&end| column[end]).collect();
    let row_span = rows.iter().max().unwrap() - rows.iter().min().unwrap();
    let column_span = columns.iter().max().unwrap() - columns.iter().min().unwrap();
    let line = row_span.min(column_span);
    // Down a column an end fills every row it covers: the slots under a tall end are not holes.
    let last_row = |node: usize| row[node] + graph.span_of(node) - 1;
    let gap = if row_span > column_span {
        let bottom = ends.iter().map(|&end| last_row(end)).max().unwrap();
        let end_slots: i32 = ends.iter().map(|&end| graph.span_of(end)).sum();
        bottom - rows.iter().min().unwrap() + 1 - end_slots
    } else {
        column_span + 1 - ends.len() as i32
    }
    .max(0);
    let no_trunk = trunk.is_some_and(|(distinct, total)| distinct as f64 >= total as f64 * trunk_ratio);
    // Comb: the shared node stands along the line of the ends rather than opposite it. Read along the longer span of the ends
    // whether or not they stand in one line, so an end off the line does not take the facing's charge away; ends as
    // far apart down as across are read along the axis that faces the shared node better.
    let (mut comb, mut center, mut center_floor) = (0.0, 0.0, 0.0);
    if ends.len() >= 2 {
        let facing = |across: bool| -> (f64, f64, f64) {
            let axis = if across { column } else { row };
            // Down a column the line of the ends and the shared node run to the last rows they cover.
            let end = |node: usize| if across { column[node] } else { last_row(node) } as f64;
            let low = ends.iter().map(|&end| axis[end]).min().unwrap() as f64;
            let high = ends.iter().map(|&node| end(node)).fold(f64::MIN, f64::max);
            let (common, common_end) = (axis[node] as f64, end(node));
            let twice_off = (common + common_end) - (low + high);
            let floor = if twice_off.abs() % 2.0 == 1.0 { 0.5 } else { 0.0 };
            ((low - common_end).max(common - high).max(0.0), twice_off.abs() / 2.0, floor)
        };
        let axes: &[bool] = match row_span.cmp(&column_span) {
            std::cmp::Ordering::Less => &[true],
            std::cmp::Ordering::Greater => &[false],
            std::cmp::Ordering::Equal => &[true, false],
        };
        (comb, center, center_floor) = axes
            .iter()
            .map(|&across| facing(across))
            .min_by(|first, second| (first.0 + first.1).total_cmp(&(second.0 + second.1)))
            .unwrap();
    }
    Signs { line, gap, comb, center, center_floor, no_trunk, crossings }
}

/// Whether moves may mend a sign of a bundle that asks to move `culprits`: no culprit stands in a strict flow, and
/// every end stands in the container most ends stand in, in a container nested in it or around it, or in a sibling
/// of it. Ends in containers far apart can not be brought into one line by moving one of them.
pub fn bundle_mendable(graph: &DiagramGraph, ends: &[usize], culprits: &[usize]) -> bool {
    let strict = |node: usize| graph.rigid_of_node[node].is_some_and(|group| group < graph.strict_groups);
    if culprits.iter().any(|&node| strict(node)) {
        return false;
    }
    let mut counts: BTreeMap<Option<usize>, usize> = BTreeMap::new();
    for &end in ends {
        *counts.entry(graph.nodes[end].container).or_default() += 1;
    }
    let Some((&common, _)) = counts.iter().max_by_key(|&(container, count)| (*count, std::cmp::Reverse(*container))) else {
        return true;
    };
    let parent = |container: Option<usize>| container.and_then(|container| graph.containers[container].parent);
    // The canvas is the parent of the top containers: a node on it neighbours them.
    let near = |container: Option<usize>| {
        container == common
            || parent(container) == parent(common)
            || match (container, common) {
                (Some(first), Some(second)) => {
                    graph.container_contains(first, second) || graph.container_contains(second, first)
                }
                _ => false,
            }
    };
    ends.iter().all(|&end| near(graph.nodes[end].container))
}

/// Whether two ports are one port to a bundle: the same port, or two ports of the left or the right side of a node of
/// several rows, where each end enters the row it stands level with.
pub fn one_port(graph: &DiagramGraph, ports: &[Port], first: usize, second: usize) -> bool {
    let (a, b) = (&ports[first], &ports[second]);
    first == second
        || (a.node == b.node
            && a.side == b.side
            && (a.side == LEFT || a.side == RIGHT)
            && a.node < graph.nodes.len()
            && graph.span_of(a.node) > 1)
}

/// The sides of `node` beyond which `other` lies: along the axis on which it is farther by slots — columns across,
/// rows between the rows the nodes cover down. Diagonal — as far across as down — it lies beyond two sides: the one
/// across first, then the one down or up. None — the nodes stand level in one column.
fn sides_toward(graph: &DiagramGraph, row: &[i32], column: &[i32], node: usize, other: usize) -> Option<(usize, Option<usize>)> {
    let across = column[other] - column[node];
    let down = graph.rows_apart(row, node, other);
    if across == 0 && down == 0 {
        return None;
    }
    let horizontal = if across > 0 { RIGHT } else { LEFT };
    let vertical = if down > 0 { DOWN } else { UP };
    Some(match across.abs().cmp(&down.abs()) {
        std::cmp::Ordering::Greater => (horizontal, None),
        std::cmp::Ordering::Less => (vertical, None),
        std::cmp::Ordering::Equal => (horizontal, Some(vertical)),
    })
}

/// Fan is a block in this candidate: can be a block, is not split and not loose.
pub fn is_block(graph: &DiagramGraph, genes: &Genes, fan: usize) -> bool {
    graph.fans[fan].blockable && !genes.is_fan_split(fan) && !genes.is_fan_loose(fan)
}

pub fn block_fans(graph: &DiagramGraph, genes: &Genes) -> Vec<usize> {
    (0..graph.fans.len())
        .filter(|&fan| is_block(graph, genes, fan))
        .collect()
}

/// Fan block that contains a node.
pub fn block_of_node(graph: &DiagramGraph, genes: &Genes, node: usize) -> Option<usize> {
    block_fans(graph, genes)
        .into_iter()
        .find(|&fan| graph.fans[fan].members.contains(&node))
}

/// Block targets stand side by side in one column or row in fan order (forward or reverse). In a column a target
/// starts right below the slots the previous one covers; in a row the tops of the targets stand on one row.
pub fn block_slots_valid(graph: &DiagramGraph, row: &[i32], column: &[i32], fan: usize) -> bool {
    let members = &graph.fans[fan].members;
    if members.len() < 2 {
        return true;
    }
    let same_column = members
        .iter()
        .all(|&member| column[member] == column[members[0]]);
    let same_row = members.iter().all(|&member| row[member] == row[members[0]]);
    if same_column {
        let forward = members.windows(2).all(|pair| row[pair[1]] == row[pair[0]] + graph.span_of(pair[0]));
        let backward = members.windows(2).all(|pair| row[pair[0]] == row[pair[1]] + graph.span_of(pair[1]));
        return forward || backward;
    }
    if !same_row {
        return false;
    }
    let step = column[members[1]] - column[members[0]];
    (step == 1 || step == -1) && members.windows(2).all(|pair| column[pair[1]] - column[pair[0]] == step)
}

/// The axis the targets of a block follow one another along — `Down` a column, `Right` a row —, the target side facing the
/// shared node and the corridor of the spine, across that axis.
/// Column right of the shared node — enter from the left; left of it — from the right; same column — from the left.
/// Row below the shared node — enter from the top; above — from the bottom; same row — from the top.
fn block_orientation(graph: &DiagramGraph, row: &[i32], column: &[i32], fan: usize) -> (Axis, Side, i32) {
    let members = &graph.fans[fan].members;
    let common = graph.fans[fan].common_node;
    if members.iter().all(|&member| column[member] == column[members[0]]) {
        let members_column = column[members[0]];
        if members_column >= column[common] {
            (Axis::Down, LEFT, members_column)
        } else {
            (Axis::Down, RIGHT, members_column + 1)
        }
    } else {
        let members_row = row[members[0]];
        if members_row >= row[common] {
            (Axis::Right, UP, members_row)
        } else {
            // From below the spine runs under the lowest target: after the slots the tallest one covers.
            (Axis::Right, DOWN, members_row + members.iter().map(|&member| graph.span_of(member)).max().unwrap_or(1))
        }
    }
}

/// Block geometry of a candidate. The spine runs outside the frames holding the targets when the shared node
/// is not in them: offset at least that frame's padding plus a gap.
pub fn plan_fan_blocks(
    graph: &DiagramGraph,
    genes: &Genes,
    sizes: &RailSizes,
    settings: &Settings,
) -> FanPlan {
    let mut plan = FanPlan {
        blocks: BTreeMap::new(),
        corridor_rails: [HashMap::default(), HashMap::default()],
    };
    let blocks: Vec<usize> = block_fans(graph, genes)
        .into_iter()
        .filter(|&fan| block_slots_valid(graph, &genes.row, &genes.column, fan))
        .collect();
    if blocks.is_empty() {
        return plan;
    }
    let rects = crate::flows::all_bound_rects(graph, genes);
    let frames = if graph.containers.is_empty() {
        Vec::new()
    } else {
        sizes.frame_offsets(graph, &rects, None)
    };
    // The widest padding on a side of the frames around one node that do not hold the other.
    let padding = |node: usize, other: usize, side: Side| -> f64 {
        let shared: HashSet<usize> = graph.nodes[other].container_chain.iter().copied().collect();
        graph.nodes[node]
            .container_chain
            .iter()
            .take_while(|container| !shared.contains(container))
            .map(|&container| {
                let frame = &frames[container];
                [frame.right, frame.bottom, frame.left, frame.top][side]
            })
            .fold(0.0, f64::max)
    };
    for fan in blocks {
        let (orientation, facing_side, corridor_index) = block_orientation(graph, &genes.row, &genes.column, fan);
        let label_offset = spine_offset_for_labels(graph, fan, orientation, sizes, settings);
        let (common, first) = (graph.fans[fan].common_node, graph.fans[fan].members[0]);
        // The frames around the targets and not around the shared node stand between the targets and the spine.
        let frame_rails = padding(first, common, facing_side);
        let spine_offset = if frame_rails > 0.0 {
            (frame_rails
                + (sizes.frame_clearance + sizes.route_clearance as f64).max(label_offset as f64))
            .ceil() as i32
        } else {
            label_offset
        };
        plan.blocks.insert(
            fan,
            FanBlockGeometry {
                facing_side,
                spine_offset,
            },
        );
        // The spine runs along the targets, in a corridor across their axis.
        let needs = &mut plan.corridor_rails[orientation.other() as usize];
        let trunk = trunk_room_for_label(graph, fan, orientation, sizes, settings);
        // Those around the shared node and not around the targets stand on the far side of the corridor.
        let far_frames = padding(common, first, OPPOSITE_SIDE[facing_side]).ceil() as i32;
        let need = needs.entry(corridor_index).or_insert(0);
        *need = (*need).max(spine_offset + settings.search.fan_spine_clearance.max(trunk) + far_frames);
    }
    plan
}

/// Room for relation labels between neighbouring columns: the corridor holds the whole label.
/// Relations of fan blocks do not count: their label sits on a branch and is included in the spine offset.
pub fn label_corridor_needs(
    graph: &DiagramGraph,
    genes: &Genes,
    sizes: &RailSizes,
    settings: &Settings,
    block_fans: &BTreeMap<usize, FanBlockGeometry>,
) -> HashMap<i32, i32> {
    let mut needs = HashMap::default();
    for edge in &graph.edges {
        let Some(length) = label_length(sizes, edge.label.as_deref(), edge.technology.as_deref(), true, settings) else {
            continue;
        };
        if edge.fan.is_some_and(|fan| block_fans.contains_key(&fan)) {
            continue;
        }
        let column_delta = genes.column[edge.target] - genes.column[edge.source];
        if column_delta.abs() != 1 {
            continue;
        }
        let corridor = genes.column[edge.source].max(genes.column[edge.target]);
        // A label may sit over the straight piece at the source; the target keeps room for the arrowhead.
        let rails = (length + sizes.port_straight as f64).ceil() as i32;
        let need = needs.entry(corridor).or_insert(0);
        *need = (*need).max(rails);
    }
    // A fan of several looks is no block, yet its lines leave by one port and run one trunk: its shared label keeps
    // the room on the trunk a block's label has, in the corridor next to the shared node its ends stand across.
    for fan in &graph.fans {
        let several_looks = fan.edges.iter().any(|&edge| graph.edges[edge].group != graph.edges[fan.edges[0]].group);
        if !several_looks {
            continue;
        }
        let Some(length) = label_length(sizes, fan.label.as_deref(), fan.technology.as_deref(), true, settings) else {
            continue;
        };
        let hub = genes.column[fan.common_node];
        let rails = (length + sizes.port_straight as f64).ceil() as i32;
        for delta in [-1, 1] {
            if fan.members.iter().any(|&member| genes.column[member] - hub == delta) {
                let need = needs.entry(hub.max(hub + delta)).or_insert(0);
                *need = (*need).max(rails);
            }
        }
    }
    needs
}

/// The length a label takes along a line, rails: its wrap variant shortest along the line — long labels do not spread
/// the diagram — and `labels.end_inset` at both ends. `horizontal` — the line runs across columns. None — no label.
fn label_length(sizes: &RailSizes, label: Option<&str>, technology: Option<&str>, horizontal: bool, settings: &Settings) -> Option<f64> {
    let shapes = sizes.edge_label_shapes(label, technology);
    let along = shapes.iter().map(|shape| if horizontal { shape.width } else { shape.height }).reduce(f64::min)?;
    Some(along + 2.0 * settings.labels.end_inset)
}

/// The length a branch needs for the own label of a relation, in rails: its `label_length` and a rail. `horizontal` —
/// the branch runs across columns. None — the relation has no label.
pub fn branch_label_rails(
    graph: &DiagramGraph,
    edge: usize,
    horizontal: bool,
    sizes: &RailSizes,
    settings: &Settings,
) -> Option<i32> {
    let edge = &graph.edges[edge];
    let length = label_length(sizes, edge.label.as_deref(), edge.technology.as_deref(), horizontal, settings)?;
    Some((length + 1.0).ceil() as i32)
}

/// The fan has a shared label to draw: a label or a technology, and a relation without a label of its own to carry it.
pub fn has_shared_label(graph: &DiagramGraph, fan: usize) -> bool {
    let fan = &graph.fans[fan];
    (fan.label.is_some() || fan.technology.is_some()) && fan.edges.iter().any(|&edge| !graph.edges[edge].has_label())
}

/// Spine offset from the targets in rails: fan relation labels sit on the branches.
fn spine_offset_for_labels(
    graph: &DiagramGraph,
    fan: usize,
    orientation: Axis,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    let mut need = sizes.port_straight + 1;
    for &edge in &graph.fans[fan].edges {
        if let Some(rails) = branch_label_rails(graph, edge, orientation == Axis::Down, sizes, settings) {
            need = need.max(rails);
        }
    }
    need
}

/// Room for the fan's shared label on the trunk, between the shared node and the spine, in rails; 0 without the
/// price `score.costs.fan_label_off_trunk` or without a shared label. The wrap variant shortest along the trunk counts.
fn trunk_room_for_label(
    graph: &DiagramGraph,
    fan: usize,
    orientation: Axis,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    if !(settings.score.costs.fan_label_off_trunk > 0.0) || !has_shared_label(graph, fan) {
        return 0;
    }
    let fan = &graph.fans[fan];
    label_length(sizes, fan.label.as_deref(), fan.technology.as_deref(), orientation == Axis::Down, settings)
        .map_or(0, |length| (length + 2.0 * sizes.label_clearance).ceil() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genes::{AvoidedSides, Genes};
    use crate::score::tests::{part, scored_edited};
    use crate::score::{DefectKind, Score};
    use crate::settings::Settings;

    /// The prices of the signs in the tests below.
    const OUT: f64 = 40.0;
    const LINE: f64 = 20.0;
    const GAP: f64 = 10.0;
    const CENTER: f64 = 5.0;

    /// Three relations out of one node, no fan.
    const OUT_OF_HUB: &str = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "relations":[{"from":"hub","to":"a"},{"from":"hub","to":"b"},{"from":"hub","to":"c"}]}"#;
    /// The ends down one column three columns right of the hub, the hub level with the middle one.
    const WHOLE: [(i32, i32); 4] = [(1, 0), (0, 3), (1, 3), (2, 3)];
    /// Every relation leaves the hub by its right side: one bundle into the ends' left sides. Alone the router takes the
    /// top and the bottom of the hub for the ends above and below.
    const ONE_PORT: [Edit; 3] = [(0, false, &[UP, DOWN, LEFT]), (1, false, &[UP, DOWN, LEFT]), (2, false, &[UP, DOWN, LEFT])];
    /// Into the hub by its left side only.
    const INTO_ONE_PORT: [Edit; 3] =
        [(0, true, &[UP, DOWN, RIGHT]), (1, true, &[UP, DOWN, RIGHT]), (2, true, &[UP, DOWN, RIGHT])];

    /// A relation that may not enter (true) or leave (false) by these sides.
    type Edit = (usize, bool, &'static [usize]);

    /// The edits of a bundle out of one port, and more.
    fn one_port(more: &[Edit]) -> Vec<Edit> {
        ONE_PORT.iter().chain(more).copied().collect()
    }

    fn priced() -> Settings {
        let mut settings = Settings::for_tests_without_fan_keys();
        // The bundles of these tests are laid by the routing order of seed 1's initial placement.
        settings.search.gene_free_routing = false;
        let costs = &mut settings.score.costs;
        let signs = &mut costs.signs;
        (signs.port.gathered, signs.side) = (OUT, OUT);
        (signs.line, signs.gap, signs.center.gathered) = (LINE, GAP, CENTER);
        settings
    }

    /// The genes with the edits: a later edit of a relation's end replaces an earlier one.
    fn avoid(edits: &[Edit]) -> impl Fn(&mut Genes) + '_ {
        move |genes: &mut Genes| {
            for &(edge, incoming, sides) in edits {
                let avoided = genes.avoided_sides.entry(edge).or_insert_with(AvoidedSides::default);
                if incoming { avoided.incoming = sides.to_vec() } else { avoided.outgoing = sides.to_vec() }
            }
        }
    }

    fn score(json: &str, slots: &[(i32, i32)], edit: impl Fn(&mut Genes)) -> Score {
        scored_edited(json, slots, &priced(), edit).1
    }

    fn signs(score: &Score, sign: BundleSign) -> Vec<&crate::score::Defect> {
        score.defects.iter().filter(|defect| defect.kind == DefectKind::Bundle(sign)).collect()
    }

    /// Scenarios 1–3 and 5: a bundle of all three pays nothing, and the genes no longer make an odd relation — a member
    /// forbidden its end's side or the bundle's port keeps both: its far end faces back across the bundle's side,
    /// its port is the bundle's. The signs stay for a bundle the routing can not lay whole.
    #[test]
    fn the_genes_part_no_bundle() {
        let whole = score(OUT_OF_HUB, &WHOLE, avoid(&ONE_PORT));
        assert_eq!(part(&whole, "bundle"), 0.0, "{}", whole.summary());
        for edits in [one_port(&[(2, true, &[LEFT])]), one_port(&[(0, true, &[LEFT]), (2, true, &[LEFT])]), one_port(&[(2, false, &[RIGHT])])] {
            let held = score(OUT_OF_HUB, &WHOLE, avoid(&edits));
            assert_eq!(part(&held, "bundle"), 0.0, "{}", held.summary());
            assert!(held.defects.iter().all(|defect| !matches!(defect.kind, DefectKind::Bundle(_))), "{:?}", held.defects);
        }
    }

    /// Scenario 4 for the signs of the slots: an end off the line, a gap among the ends, the hub off their middle —
    /// each is a defect of its sign at its price, which the whole bundle does not pay. The facing defect names the hub.
    #[test]
    fn each_broken_sign_scores_worse() {
        let whole = score(OUT_OF_HUB, &WHOLE, avoid(&ONE_PORT));
        assert_eq!(part(&whole, "bundleSigns"), 0.0, "{}", whole.summary());
        let mut off_line = WHOLE;
        off_line[3] = (2, 4);
        let off_line = score(OUT_OF_HUB, &off_line, avoid(&ONE_PORT));
        assert_eq!(signs(&off_line, BundleSign::Line).iter().map(|defect| defect.penalty).sum::<f64>(), LINE);
        let mut gap = WHOLE;
        gap[3] = (3, 3);
        let gap = score(OUT_OF_HUB, &gap, avoid(&ONE_PORT));
        assert_eq!(signs(&gap, BundleSign::Gap).iter().map(|defect| defect.penalty).sum::<f64>(), GAP);
        // With the gap the middle of the ends' column lies half a row below the hub: as near as a hub of one row can
        // stand, no fault.
        assert!(signs(&gap, BundleSign::Facing).is_empty(), "{:?}", gap.defects);
        // The hub level with the top end: a row off the middle of the ends.
        let high = score(OUT_OF_HUB, &high_slots(), avoid(&ONE_PORT));
        let facing = signs(&high, BundleSign::Facing);
        assert_eq!((facing.len(), facing[0].penalty, facing[0].nodes.as_slice()), (1, CENTER, [0].as_slice()));
        // An end moved off the line keeps the facing it broke: the line is paid on top of it.
        let mut high_off_line = high_slots();
        high_off_line[3] = (2, 4);
        let high_off_line = score(OUT_OF_HUB, &high_off_line, avoid(&ONE_PORT));
        let paid = |score: &Score, sign| signs(score, sign).iter().map(|defect| defect.penalty).sum::<f64>();
        assert_eq!((paid(&high_off_line, BundleSign::Facing), paid(&high_off_line, BundleSign::Line)), (CENTER, LINE));
        for broken in [&off_line, &gap, &high] {
            assert!(broken.total > whole.total, "{} | {}", broken.summary(), whole.summary());
        }
        assert!(part(&high_off_line, "bundleSigns") > part(&high, "bundleSigns"));
    }

    /// The hub level with the top end of the column of its ends.
    fn high_slots() -> [(i32, i32); 4] {
        let mut high = WHOLE;
        high[0] = (0, 0);
        high
    }

    /// Scenario 4 for the signs of the lines: the trunk and the crossings as `signs` reads them.
    #[test]
    fn trunk_and_crossings_are_read_from_their_measures() {
        let graph = DiagramGraph::from_spec(&crate::spec::tests::spec_from_json(OUT_OF_HUB)).unwrap();
        let (row, column): (Vec<i32>, Vec<i32>) = WHOLE.iter().copied().unzip();
        let read = |trunk, crossings| super::signs(&graph, 0, &[1, 2, 3], &row, &column, trunk, 0.95, crossings);
        assert!(read(Some((19, 20)), 0).no_trunk, "lines that share one step of twenty");
        assert!(!read(Some((12, 20)), 0).no_trunk);
        assert!(!read(None, 0).no_trunk);
        assert_eq!(read(None, 2).crossings, 2);
    }

    /// Scenario 6: ends in containers far apart can not be brought into one line, nor can a node of a strict flow be
    /// moved: the sign is priced, but the search spends no move on it. Siblings and nested containers can.
    #[test]
    fn far_ends_and_fixed_nodes_are_not_mended() {
        let spec = r#"{"containers":[{"id":"x","contains":["a","b"]},{"id":"y","contains":["z","d"]},{"id":"z","contains":["c"]},
                         {"id":"w","contains":["e"]}],
            "nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},
                     {"id":"d","name":"D"},{"id":"e","name":"E"},{"id":"f","name":"F"},{"id":"g","name":"G"}],
            "flows":[{"id":"list","kind":"column","items":["f","g"]}]}"#;
        let graph = DiagramGraph::from_spec(&crate::spec::tests::spec_from_json(spec)).unwrap();
        let id = |name: &str| graph.nodes.iter().position(|node| node.id == name).unwrap();
        let (a, b, c, d, e, f) = (id("a"), id("b"), id("c"), id("d"), id("e"), id("f"));
        assert!(!bundle_mendable(&graph, &[a, b, c], &[a, b, c]), "c in a container nested in a sibling of the others'");
        assert!(bundle_mendable(&graph, &[a, b, e], &[a, b, e]), "e in a sibling of the others' container");
        assert!(bundle_mendable(&graph, &[c, d, d], &[c, d]), "c nested in the others' container");
        assert!(!bundle_mendable(&graph, &[a, b], &[f]), "f stands in a strict flow");
        let mut off_line = WHOLE;
        off_line[3] = (2, 4);
        let far = OUT_OF_HUB.replacen(r#""nodes""#, r#""containers":[{"id":"x","contains":["a","b"]},{"id":"y","contains":["z"]},{"id":"z","contains":["c"]}],"nodes""#, 1);
        let (graph, scored) = scored_edited(&far, &off_line, &priced(), avoid(&ONE_PORT));
        let line = signs(&scored, BundleSign::Line);
        assert!(!line.is_empty() && line.iter().all(|defect| !defect.mendable), "{:?}", scored.defects);
        let genes = crate::placement::initial_placement(&graph, 1, &priced().placement);
        let (chosen, _) = crate::defects::search_defects(&graph, &genes, &scored, &priced().search);
        assert!(chosen.iter().all(|defect| defect.kind != DefectKind::Bundle(BundleSign::Line)));
    }

    /// Scenario 7: relations into one node form their bundles alike.
    #[test]
    fn incoming_relations_form_bundles_alike() {
        let into_hub = OUT_OF_HUB.replace(r#"{"from":"hub","to":"a"},{"from":"hub","to":"b"},{"from":"hub","to":"c"}"#,
            r#"{"from":"a","to":"hub"},{"from":"b","to":"hub"},{"from":"c","to":"hub"}"#);
        let mirrored = [(1, 3), (0, 0), (1, 0), (2, 0)];
        let whole = score(&into_hub, &mirrored, avoid(&INTO_ONE_PORT));
        assert_eq!(part(&whole, "bundle"), 0.0, "{}", whole.summary());
        let edits: Vec<Edit> = INTO_ONE_PORT.iter().copied().chain([(2, false, &[RIGHT][..])]).collect();
        // A member forbidden its far end's side keeps it, facing back across the bundle's side.
        let held = score(&into_hub, &mirrored, avoid(&edits));
        assert_eq!(part(&held, "bundle"), 0.0, "{}", held.summary());
    }

    /// Scenario 8: at the old values no bundle is priced; the prices add exactly their parts.
    #[test]
    fn the_old_values_price_no_bundle() {
        let edits = one_port(&[(2, true, &[LEFT])]);
        let odd = avoid(&edits);
        let (_, old) = scored_edited(OUT_OF_HUB, &WHOLE, &Settings::for_tests_without_fan_keys(), &odd);
        assert_eq!(part(&old, "bundle") + part(&old, "bundleSigns"), 0.0);
        assert!(old.defects.iter().all(|defect| !matches!(defect.kind, DefectKind::Bundle(_))));
        let new = score(OUT_OF_HUB, &WHOLE, &odd);
        assert_eq!(new.total - old.total, part(&new, "bundle") + part(&new, "bundleSigns"));
    }

    /// The side of a relation's bundle: along the axis on which the other end is farther. An end diagonal to the node joins
    /// the side more of the other ends lie beyond, whatever its route; on a tie of counts, the side its route takes.
    /// Relations of an explicit fan form no gathered bundle.
    #[test]
    fn groups_take_the_side_of_the_farther_axis() {
        let graph = DiagramGraph::from_spec(&crate::spec::tests::spec_from_json(OUT_OF_HUB)).unwrap();
        let (row, column) = (vec![1, 0, 1, 3], vec![0, 3, 3, 3]);
        assert_eq!(sides_toward(&graph, &row, &column, 0, 1), Some((RIGHT, None)));
        let row = vec![0, 0, 1, 3];
        assert_eq!(sides_toward(&graph, &row, &column, 0, 3), Some((RIGHT, Some(DOWN))), "diagonal: across, then down");
        let sides = |row: Vec<i32>, column: Vec<i32>| -> Vec<(usize, Vec<usize>)> {
            relations(&graph, &row, &column, &[None, None, None], true).into_iter().map(|bundle| (bundle.side.unwrap(), bundle.relations)).collect()
        };
        // Two ends straight below, one diagonal: one bundle below, whatever the route of the diagonal one.
        assert_eq!(sides(vec![0, 2, 3, 1], vec![0, 0, 1, 1]), [(DOWN, vec![0, 1, 2])]);
        // Two ends straight right, the same diagonal one: one bundle to the right.
        assert_eq!(sides(vec![0, 0, 0, 1], vec![0, 2, 3, 1]), [(RIGHT, vec![0, 1, 2])]);
        let fan = OUT_OF_HUB.replace(r#""to":"a"}"#, r#""to":"a","fan":"f"}"#).replace(r#""to":"b"}"#, r#""to":"b","fan":"f"}"#)
            .replacen(r#""nodes""#, r#""fans":[{"id":"f"}],"nodes""#, 1);
        let graph = DiagramGraph::from_spec(&crate::spec::tests::spec_from_json(&fan)).unwrap();
        let (row, column) = (vec![1, 0, 1, 2], vec![0, 3, 3, 3]);
        let bundles = relations(&graph, &row, &column, &[None, None, None], true);
        assert_eq!(bundles.iter().map(|bundle| (bundle.explicit, bundle.relations.as_slice())).collect::<Vec<_>>(), [(Some(0), [0, 1].as_slice())], "the fan, and one relation left: no gathered bundle");
    }

    /// A diagonal end counts the ends of the node's explicit fans straight beyond a side: two fan ends straight below
    /// against one plain end straight right send it below, where it stands alone — no gathered bundle, no stray for a
    /// line that leaves by the fan's port —, for the score and the router's mates alike. Without the key the plain end
    /// alone decides: a bundle to the right.
    #[test]
    fn a_diagonal_end_counts_the_fan_ends_straight_beyond() {
        let spec = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
            "fans":[{"id":"f"}],
            "relations":[{"from":"hub","to":"a","fan":"f"},{"from":"hub","to":"b","fan":"f"},{"from":"hub","to":"c"},{"from":"hub","to":"d"}]}"#;
        let graph = DiagramGraph::from_spec(&crate::spec::tests::spec_from_json(spec)).unwrap();
        // The hub; a and b straight below; c diagonal, below and right; d straight right.
        let (row, column) = (vec![0, 2, 3, 1, 0], vec![0, 0, 1, 1, 2]);
        let gathered = |fan_ends: bool| -> Vec<(usize, Vec<usize>)> {
            relations(&graph, &row, &column, &vec![None; 4], fan_ends)
                .into_iter()
                .filter(|bundle| bundle.explicit.is_none())
                .map(|bundle| (bundle.side.unwrap(), bundle.relations))
                .collect()
        };
        assert_eq!(gathered(false), [(RIGHT, vec![2, 3])]);
        assert!(gathered(true).is_empty());
        assert_eq!(mates(&graph, &row, &column, false)[2][0], [3]);
        assert!(mates(&graph, &row, &column, true)[2][0].is_empty());
    }

    /// A gate whose fan goes into three nodes of one quay; the crane has three children, so it takes more than one
    /// slot. `apart` puts the scale outside the quay.
    fn quay(apart: bool) -> String {
        let contains = if apart { r#"["crane","yard"]"# } else { r#"["crane","scale","yard"]"# };
        format!(
            r#"{{"nodes":[{{"id":"gate","name":"Gate"}},
                 {{"id":"crane","name":"Crane","children":[{{"name":"Hoist"}},{{"name":"Spreader"}},{{"name":"Cab"}}]}},
                 {{"id":"scale","name":"Scale"}},{{"id":"yard","name":"Yard"}}],
               "containers":[{{"id":"quay","label":"Quay","contains":{contains}}}],
               "fans":[{{"id":"load"}}],
               "relations":[{{"from":"gate","to":"crane","fan":"load"}},{{"from":"gate","to":"scale","fan":"load"}},
                            {{"from":"gate","to":"yard","fan":"load"}}]}}"#
        )
    }

    /// The graph of a spec with the spans its texts need, tall fan blocks allowed or not.
    fn graph_of(json: &str, settings: &Settings, allow: bool) -> (DiagramGraph, RailSizes) {
        let spec = crate::spec::tests::spec_from_json(json);
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        if allow {
            graph.allow_tall_fan_blocks();
        }
        (graph, sizes)
    }

    /// Genes with the nodes of the spec in the given slots, the covered slots under them.
    fn genes_at(graph: &DiagramGraph, settings: &Settings, slots: &[(i32, i32)]) -> Genes {
        let mut genes = crate::placement::initial_placement(graph, 1, &settings.placement);
        for (node, &(row, column)) in slots.iter().enumerate() {
            (genes.row[node], genes.column[node]) = (row, column);
        }
        genes.split_fans.clear();
        genes.loose_fans.clear();
        graph.restore_covered(&mut genes);
        genes
    }

    /// The fan is routed as a block: every relation routed, each branch leaving one spine — the point before the
    /// port of every target lies on one line along the facing side.
    fn one_spine(graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, genes: &Genes, vertical: bool) {
        assert!(crate::placement::placement_is_valid(graph, genes));
        assert!(is_block(graph, genes, 0) && block_slots_valid(graph, &genes.row, &genes.column, 0));
        let context = crate::evaluation::EvaluationContext::new(graph, sizes, settings);
        let evaluation = crate::evaluation::evaluate(&context, genes, None);
        assert!(evaluation.failed_edges.is_empty(), "every relation of the fan is routed");
        // The last piece of every branch runs across the spine into its port; a branch straight from the gate, or
        // straight on from the trunk's corner, has no bend on the spine, the others turn off it.
        let across = |point: (i32, i32)| if vertical { point.0 } else { point.1 };
        let along = |point: (i32, i32)| if vertical { point.1 } else { point.0 };
        let last_pieces: Vec<((i32, i32), (i32, i32), usize)> = graph.fans[0]
            .edges
            .iter()
            .map(|&edge| {
                let points = &evaluation.router.routes[edge].as_ref().expect("routed").points;
                (points[points.len() - 2], points[points.len() - 1], points.len())
            })
            .collect();
        // A branch whose end stands in line with the spine runs straight on from the trunk's corner: no turn off it.
        let turns: Vec<i32> =
            last_pieces.iter().filter(|piece| piece.2 > 3).map(|&(before_port, _, _)| across(before_port)).collect();
        assert!(!turns.is_empty() && turns.windows(2).all(|pair| pair[0] == pair[1]), "one spine: {turns:?}");
        for (from, port, _) in last_pieces {
            assert_eq!(along(from), along(port), "the last piece is straight across the spine");
            assert!(across(from).min(across(port)) <= turns[0] && turns[0] <= across(from).max(across(port)));
        }
    }

    /// A fan into three nodes of one container, one of them tall, stands as a block with one spine: in a column, the
    /// next target right under the slots the crane covers, and in a row, the tops of the targets on one row.
    #[test]
    fn a_fan_with_a_tall_target_stands_as_a_block() {
        let settings = Settings::for_tests();
        let json = quay(false);
        let (plain, _) = graph_of(&json, &settings, false);
        assert!(plain.span_of(1) > 1, "the crane takes several slots");
        assert!(!plain.fans[0].blockable, "without the setting a tall target keeps the fan loose");
        let (graph, sizes) = graph_of(&json, &settings, true);
        assert!(graph.fans[0].blockable);
        let span = graph.span_of(1);
        // A column right of the gate: crane, scale under its last slot, yard.
        let column = genes_at(&graph, &settings, &[(0, 0), (0, 1), (span, 1), (span + 1, 1)]);
        one_spine(&graph, &sizes, &settings, &column, true);
        // A gap under the crane is no block.
        let gap = genes_at(&graph, &settings, &[(0, 0), (0, 1), (span + 1, 1), (span + 2, 1)]);
        assert!(!block_slots_valid(&graph, &gap.row, &gap.column, 0));
        // A row under the gate: the tops on one row.
        let row = genes_at(&graph, &settings, &[(0, 1), (2, 0), (2, 1), (2, 2)]);
        one_spine(&graph, &sizes, &settings, &row, false);
        // A row over the gate: the spine runs under the crane, the lowest box.
        let above = genes_at(&graph, &settings, &[(span + 1, 1), (0, 0), (0, 1), (0, 2)]);
        one_spine(&graph, &sizes, &settings, &above, false);
    }

    /// Targets in different containers stay loose, with the setting too.
    #[test]
    fn a_fan_across_containers_stays_loose() {
        let settings = Settings::for_tests();
        let (graph, _) = graph_of(&quay(true), &settings, true);
        assert!(!graph.fans[0].blockable);
    }

    /// The moves of a fan block carry a tall target whole: every place of the block is a valid placement with the
    /// block in one line. The initial placements keep the crane whole too.
    #[test]
    fn place_fan_carries_a_tall_target_whole() {
        let settings = Settings::for_tests();
        let (graph, _) = graph_of(&quay(false), &settings, true);
        let span = graph.span_of(1);
        let genes = genes_at(&graph, &settings, &[(1, 0), (0, 2), (span, 2), (span + 1, 2)]);
        let children = crate::mutations::place_fan(
            &graph,
            &genes,
            0,
            crate::mutations::FanPlaces::All,
            &mut crate::random::Random::new(1),
            usize::MAX,
        );
        assert!(!children.is_empty());
        for child in &children {
            assert!(crate::placement::placement_is_valid(&graph, child), "{}", child.operation);
            assert!(block_slots_valid(&graph, &child.row, &child.column, 0), "{}", child.operation);
        }
        for seed in 1..=8 {
            let genes = crate::placement::initial_placement(&graph, seed, &settings.placement);
            assert!(crate::placement::placement_is_valid(&graph, &genes), "seed {seed}");
        }
    }
}
