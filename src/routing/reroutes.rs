//! The corrections: moves that keep the slots and lay relations anew under a restriction — other sides or ports,
//! more or fewer rails, one side for a fan, the trunk of a fan tree moved, two relations trading ports, a band chain
//! levelled, every shape of a fan tree. The correction loop answers a defect by the corrections of its row
//! (`corrections.rs`, `apply_correction`); the passes of a laying call the moves of every variant directly.

use crate::routing::evaluation::EvaluationSummary;
use crate::genes::{AvoidedSides, Laying, NEAREST_FIRST, SEPARATE_LINES};
use crate::graph::{DiagramGraph, FanDirection};
use crate::random::Random;
use crate::score::Defect;
use crate::settings::SearchSettings;
use crate::slots::{Axis, DOWN, LEFT, OPPOSITE_SIDE, RIGHT, SIDES, Side, UP, side_axis};
use std::collections::BTreeMap;
use crate::hashing::HashSet;

/// A child with the relations it routes anew and the name of its move.
fn finish(mut child: Laying, changed_edges: Vec<usize>, operation: String) -> Laying {
    child.changed_edges = changed_edges;
    child.operation = operation;
    child
}

/// `search.final_tree_shapes`: every other shape of every fan the layout routes as one tree — those its laying keeps a
/// shape for — gives a child, the fan's relations routed anew in it.
pub fn tree_shape_children(graph: &DiagramGraph, genes: &Laying) -> Vec<Laying> {
    let mut children = Vec::new();
    for (&fan, &current) in &genes.fan_hub_sides {
        for code in crate::routing::hubs::every_tree_shape(graph, genes, fan) {
            if code == current {
                continue;
            }
            let mut child = genes.child();
            child.fan_hub_sides.insert(fan, code);
            children.push(finish(child, graph.fans[fan].edges.clone(), format!("tree-shape {} {code}", graph.fans[fan].id)));
        }
    }
    children
}

/// A correction of a defect: the loop's moves, each a restriction the relations of the defect are laid anew under.
#[derive(Clone, Copy, Debug)]
pub enum Correction {
    /// `reroute near`: the defect's relations and those next to them.
    RerouteNear,
    /// `reroute sides` of the defect's first relation.
    RerouteSides,
    /// `reroute sides` of a random relation of the defect.
    RerouteSidesAny,
    /// `reroute fan-side`: one side for the branches of the defect's fan.
    RerouteFanSide,
    /// `reroute other-port`: a relation of the defect off the port it takes at a node of the defect. Only with
    /// `routing.ports_per_side` above 1.
    RerouteOtherPort,
    /// `reroute chain-ports`: a band of the defect's chain takes the port of its side level with the other band at the
    /// defect's node (`chain_level_children`). Only with `routing.ports_per_side` above 1.
    RerouteChainPorts,
    /// `reroute free-side`: the relations of a bundle's defect steered onto the bundle's side, relations the other way
    /// off that side.
    RerouteFreeSide,
    /// `reroute rails +`: more rails in a corridor next to the defect's nodes.
    RerouteAddRails,
    /// `reroute rails -`: fewer added rails in a corridor.
    RerouteDropRails,
    /// The trunk of a fan tree of the defect's relations moved over, toward its shared node: the members' turn onto it
    /// stands 1 to `search.trunk_offset_max` rails from their side of the corridor, a child each.
    RerouteTrunk,
}

/// Children of one correction for a defect; the correction's own target — a relation, a fan, a node — is picked at
/// random among the defect's culprits.
pub fn apply_correction(
    graph: &DiagramGraph,
    genes: &Laying,
    parent: &EvaluationSummary,
    defect: &Defect,
    correction: Correction,
    random: &mut Random,
    settings: &SearchSettings,
) -> Vec<Laying> {
    use Correction::*;
    let limit = settings.max_variants_per_operator;
    match correction {
        RerouteNear => reroute(graph, genes, parent, Reroute::Near(&defect.edges), random, settings, limit),
        RerouteSides => reroute(graph, genes, parent, Reroute::Sides(defect.edges[0]), random, settings, limit),
        RerouteSidesAny => {
            let edge = *random.pick(&defect.edges);
            reroute(graph, genes, parent, Reroute::Sides(edge), random, settings, limit)
        }
        RerouteFanSide => {
            reroute(graph, genes, parent, Reroute::FanSide(defect.fan.expect("fan")), random, settings, limit)
        }
        RerouteOtherPort => reroute_other_port(graph, genes, parent, &defect.edges, &defect.nodes, random, limit),
        RerouteChainPorts => chain_level_at(graph, genes, parent, defect.nodes.first().copied(), limit),
        RerouteFreeSide => reroute_free_side(graph, genes, parent, defect).into_iter().collect(),
        RerouteAddRails => reroute(graph, genes, parent, Reroute::AddRails(&defect.nodes), random, settings, limit),
        RerouteDropRails => reroute(graph, genes, parent, Reroute::DropRails, random, settings, limit),
        RerouteTrunk => trunk_children(graph, genes, defect, settings),
    }
}

/// What the unified `reroute` move is restricted by. The slots stay; relations are routed anew under the restriction.
pub enum Reroute<'a> {
    /// These relations alone, routed anew under no restriction: the baseline of `try`.
    Edges(&'a [usize]),
    /// These relations and relations running next to or crossing them.
    Near(&'a [usize]),
    /// A relation with its exit side, its entry side or both forbidden.
    Sides(usize),
    /// A relation with the port it leaves by, the port it enters by or both forbidden: another port of the side.
    OtherPort(usize),
    /// Two relations of one side of a node trade their ports and rails there.
    SwapPorts(usize, usize),
    /// The branches of a fan with every side forbidden but one.
    FanSide(usize),
    /// More rails in a corridor next to these nodes.
    AddRails(&'a [usize]),
    /// Fewer added rails in a corridor that has them.
    DropRails,
}

/// Reroute — the unified move: the same slots, relations routed anew under a restriction.
/// Operation names: `reroute edges|near|sides|fan-side|rails+|rails- …`; the second word is the restriction.
pub fn reroute(
    graph: &DiagramGraph,
    genes: &Laying,
    parent: &EvaluationSummary,
    restriction: Reroute,
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Laying> {
    match restriction {
        Reroute::Edges(edges) => vec![reroute_edges(genes, edges)],
        Reroute::Near(edges) => reroute_near(graph, genes, edges, parent, random, settings, limit),
        Reroute::Sides(edge) => reroute_sides(graph, genes, edge, parent, random, limit),
        Reroute::OtherPort(edge) => reroute_other_port(graph, genes, parent, &[edge], &[], random, limit),
        Reroute::SwapPorts(first, second) => reroute_swap_ports(graph, genes, parent, &[first, second], random, limit),
        Reroute::FanSide(fan) => reroute_fan_side(graph, genes, fan, parent, random, limit),
        Reroute::AddRails(nodes) => add_rails(graph, genes, nodes, random, settings, limit),
        Reroute::DropRails => drop_rails(graph, genes, random).into_iter().collect(),
    }
}

/// The relations routed anew under no restriction, the other routes kept.
fn reroute_edges(genes: &Laying, edges: &[usize]) -> Laying {
    let mut unique_edges: Vec<usize> = Vec::new();
    for &edge in edges {
        if !unique_edges.contains(&edge) {
            unique_edges.push(edge);
        }
    }
    let mut child = genes.child();
    child.operation = format!("reroute edges {}", unique_edges.len());
    child.changed_edges = unique_edges;
    child
}

/// Rip-up and reroute: the defect's relations and relations running next to or crossing them.
fn reroute_near(
    graph: &DiagramGraph,
    genes: &Laying,
    edges: &[usize],
    parent: &EvaluationSummary,
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Laying> {
    let mut picked: Vec<usize> = Vec::new();
    for &edge in edges {
        if !picked.contains(&edge) {
            picked.push(edge);
        }
    }
    let mut near = Vec::new();
    for &edge in edges {
        let Some(route) = &parent.routes[edge] else {
            continue;
        };
        let slots: HashSet<usize> = route.crossings.iter().copied().collect();
        for other in parent.routes.iter().flatten() {
            if picked.contains(&other.edge) {
                continue;
            }
            let close = other.crossings.iter().any(|&crossing| {
                slots.contains(&crossing)
                    || slots.contains(&(crossing + 1))
                    || (crossing > 0 && slots.contains(&(crossing - 1)))
            });
            if close {
                near.push(other.edge);
            }
        }
    }
    for edge in random.shuffled(&near) {
        if picked.len() >= settings.max_rerouted_edges {
            break;
        }
        if !picked.contains(&edge) {
            picked.push(edge);
        }
    }
    let count = picked.len();
    let alone = edges.iter().collect::<HashSet<_>>().len();
    let near_text = if count > alone { format!("+{}", count - alone) } else { "alone".to_string() };
    let variants = limit.min(settings.max_reroute_candidates);
    if variants == 0 {
        return Vec::new();
    }
    // The stream keeps the draws this move's variants took when each had a routing seed of its own and every one
    // after the first an order: the moves after it draw as they did. The variants route alike: one child.
    for _ in 1..2 * variants {
        random.next_fraction();
    }
    let mut child = reroute_edges(genes, &picked);
    child.operation = format!("reroute near {count} {near_text}");
    // A fan tree with a relation routed anew tries every hub side again.
    child.fan_hub_sides.retain(|&fan, _| !graph.fans[fan].edges.iter().any(|edge| picked.contains(edge)));
    vec![child]
}

/// Port change: forbid the exit or entry side the relation uses now. Only this relation is routed anew, the others
/// keep the parent's routes.
fn reroute_sides(
    graph: &DiagramGraph,
    genes: &Laying,
    edge: usize,
    parent: &EvaluationSummary,
    random: &mut Random,
    limit: usize,
) -> Vec<Laying> {
    let Some(route) = &parent.routes[edge] else {
        return Vec::new();
    };
    let variants = [
        AvoidedSides {
            outgoing: vec![route.source_side],
            incoming: vec![],
        },
        AvoidedSides {
            outgoing: vec![],
            incoming: vec![route.target_side],
        },
        AvoidedSides {
            outgoing: vec![route.source_side],
            incoming: vec![route.target_side],
        },
    ];
    random
        .shuffled(&variants)
        .into_iter()
        .take(limit)
        .map(|avoided| {
            let mut child = genes.child();
            let which = match (avoided.outgoing.is_empty(), avoided.incoming.is_empty()) {
                (false, true) => "exit",
                (true, false) => "entry",
                _ => "both",
            };
            let operation = format!(
                "reroute sides {} {which} out{:?} in{:?}",
                graph.edges[edge].id,
                avoided.outgoing,
                avoided.incoming
            );
            child.avoided_sides.insert(edge, avoided);
            finish(child, vec![edge], operation)
        })
        .collect()
}

/// Another port: the port a relation of `edges` takes at a node of `nodes` — at either end when `nodes` is empty — is
/// forbidden to it, and that relation alone is routed anew. With more ports a side the relation opens another port of
/// the side, or joins the middle one when the forbidden port was an extra one; with one port a side it takes another
/// side.
fn reroute_other_port(
    graph: &DiagramGraph,
    genes: &Laying,
    parent: &EvaluationSummary,
    edges: &[usize],
    nodes: &[usize],
    random: &mut Random,
    limit: usize,
) -> Vec<Laying> {
    let mut ends: Vec<(usize, bool, i32)> = Vec::new();
    for &edge in edges {
        let Some(route) = &parent.routes[edge] else {
            continue;
        };
        let data = &graph.edges[edge];
        for (at_source, node, key) in [(true, data.source, route.source_port_key), (false, data.target, route.target_port_key)] {
            if (nodes.is_empty() || nodes.contains(&node)) && !ends.contains(&(edge, at_source, key.2)) {
                ends.push((edge, at_source, key.2));
            }
        }
    }
    random
        .shuffled(&ends)
        .into_iter()
        .take(limit)
        .map(|(edge, at_source, offset)| {
            let mut child = genes.child();
            let avoided = child.avoided_ports.entry(edge).or_default();
            let ports = if at_source { &mut avoided.source } else { &mut avoided.target };
            if !ports.contains(&offset) {
                ports.push(offset);
            }
            let end = if at_source { "exit" } else { "entry" };
            let operation = format!("reroute other-port {} {end} {offset}", graph.edges[edge].id);
            finish(child, vec![edge], operation)
        })
        .collect()
}

/// Two lines of one side of a node that run together along it, the same way: their ends at the node, each oriented
/// away from it — the way they run along the side, and which of them stands ahead, nearer to where they run.
fn side_pair(
    graph: &DiagramGraph,
    parent: &EvaluationSummary,
    first: usize,
    second: usize,
) -> Option<((usize, usize), [(bool, i32); 2], usize)> {
    let (one, other) = (parent.routes[first].as_ref()?, parent.routes[second].as_ref()?);
    if graph.edges[first].group == graph.edges[second].group {
        return None;
    }
    let ends = |route: &crate::routing::router::Route| {
        [(true, route.source_port_key, route.points.clone()), (false, route.target_port_key, route.points.iter().rev().copied().collect())]
    };
    for (one_source, one_key, one_points) in ends(one) {
        for (other_source, other_key, other_points) in ends(other) {
            let (node, side) = (one_key.0, one_key.1);
            if (other_key.0, other_key.1) != (node, side) || one_key.2 == other_key.2 {
                continue;
            }
            if one_points.len() < 3 || other_points.len() < 3 {
                continue;
            }
            let along = |point: (i32, i32)| if side_axis(side) == Axis::Down { point.0 } else { point.1 };
            let way = |points: &[(i32, i32)]| (along(points[2]) - along(points[1])).signum();
            let common = way(&one_points);
            if common == 0 || way(&other_points) != common {
                continue;
            }
            // The line behind goes first: it takes the port ahead, and with it the inner rail.
            let behind = if (along(one_points[0]) - along(other_points[0])) * common < 0 { first } else { second };
            return Some(((node, side), [(one_source, one_key.2), (other_source, other_key.2)], behind));
        }
    }
    None
}

/// Swap of two lines of one side: two relations of the defect that run together along one side of a node, the same way,
/// cross where one of them leaves that way; with their ports and rails traded they do not. Each line, with every line
/// of its group at its port, keeps its path over the hubs on the other port (`moved_ports`); the line behind is routed
/// just before the line ahead (`routed_before`), so it takes the inner rail — split at its source when it leaves the
/// node —, the other the outer one. A line of another group at the port the line ahead moves to, going the other way,
/// which would close it to that line, leaves both ports and is routed anew after it.
fn reroute_swap_ports(
    graph: &DiagramGraph,
    genes: &Laying,
    parent: &EvaluationSummary,
    edges: &[usize],
    random: &mut Random,
    limit: usize,
) -> Vec<Laying> {
    let mut pairs = Vec::new();
    for (index, &first) in edges.iter().enumerate() {
        for &second in &edges[index + 1..] {
            if let Some(pair) = side_pair(graph, parent, first, second) {
                pairs.push((first, second, pair));
            }
        }
    }
    swap_children(graph, genes, parent, &pairs, random, limit)
}

/// `search.final_swap_ports`: the swaps of every two lines of one side of a node that run together along it and meet
/// on the grid — a crossing among them —, whatever defects the score keeps.
pub fn swaps_of_crossing_sides(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, random: &mut Random, limit: usize) -> Vec<Laying> {
    let routes: Vec<&crate::routing::router::Route> = parent.routes.iter().flatten().collect();
    let mut pairs = Vec::new();
    for (index, first) in routes.iter().enumerate() {
        let cells: HashSet<usize> = first.crossings.iter().copied().collect();
        for second in &routes[index + 1..] {
            if graph.edges[first.edge].group == graph.edges[second.edge].group
                || !second.crossings.iter().any(|cell| cells.contains(cell))
            {
                continue;
            }
            // Lines of one group at one port move together: one pair of the two groups at a side is enough.
            let groups = |edge: usize| graph.edges[edge].group;
            if let Some(pair) = side_pair(graph, parent, first.edge, second.edge)
                && !pairs.iter().any(|(one, other, (at, _, _)): &SidePair| {
                    (groups(*one), groups(*other), *at) == (groups(first.edge), groups(second.edge), pair.0)
                })
            {
                pairs.push((first.edge, second.edge, pair));
            }
        }
    }
    swap_children(graph, genes, parent, &pairs, random, limit)
}

/// `search.final_chain_ports`: for every band chain off one level at a node — a band in at one side, a band of its look
/// out at the opposite side (`DiagramGraph::chain_partners`), their routed ports at different levels —, a child where
/// one of the two bands takes the port of its side level with the other: it is pinned to that port
/// (`AvoidedPorts::source_pin`, `target_pin`) and routed anew, its far end free — a port of another covered row of a
/// tall node leads to another hub. Two children a pair: the band out to the level of the band in, and the band in to
/// the level of the band out. Read from the routes, not from the defects: a summary keeps the worst defects alone.
pub fn chain_level_children(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, limit: usize) -> Vec<Laying> {
    chain_level_at(graph, genes, parent, None, limit)
}

/// `chain_level_children` at one node, or at every node.
fn chain_level_at(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, at: Option<usize>, limit: usize) -> Vec<Laying> {
    let mut children = Vec::new();
    if graph.band_chains.is_empty() {
        return children;
    }
    let level = |key: (usize, usize, i32), route: &crate::routing::router::Route, at_source: bool| {
        let point = if at_source { route.points[0] } else { *route.points.last().expect("a route has points") };
        if key.1 & 1 == 0 { point.1 } else { point.0 }
    };
    for entry in 0..graph.edges.len() {
        let node = graph.edges[entry].target;
        if at.is_some_and(|at| at != node) {
            continue;
        }
        let Some(into) = parent.routes[entry].as_ref() else { continue };
        for &exit in graph.chain_partners(entry, true) {
            let Some(out) = parent.routes[exit].as_ref() else { continue };
            let (in_key, out_key) = (into.target_port_key, out.source_port_key);
            if out_key.1 != OPPOSITE_SIDE[in_key.1] {
                continue;
            }
            let shift = level(in_key, into, false) - level(out_key, out, true);
            if shift == 0 {
                continue;
            }
            // The band out to the level of the band in, then the band in to the level of the band out.
            for (edge, route, near_source, by) in [(exit, out, true, shift), (entry, into, false, -shift)] {
                let mut child = genes.child();
                let mut changed = vec![edge];
                let straight = route.points.len() == 2;
                for at_source in [near_source, !near_source] {
                    if at_source != near_source && !straight {
                        continue;
                    }
                    let key = if at_source { route.source_port_key } else { route.target_port_key };
                    let to = (key.0, key.1, key.2 + by);
                    if at_source == near_source {
                        let avoided = child.avoided_ports.entry(edge).or_default();
                        let (offsets, pin) = if at_source {
                            (&mut avoided.source, &mut avoided.source_pin)
                        } else {
                            (&mut avoided.target, &mut avoided.target_pin)
                        };
                        offsets.retain(|&offset| offset != to.2);
                        *pin = Some((to.1, to.2));
                    }
                    // A line of another group at the port the band takes, going the other way, would make it a mixed
                    // port: it is forbidden that port and routed anew after the band.
                    for other in parent.routes.iter().flatten().filter(|other| graph.edges[other.edge].group != graph.edges[edge].group) {
                        for (other_source, other_key) in [(true, other.source_port_key), (false, other.target_port_key)] {
                            if other_key != to || other_source == at_source {
                                continue;
                            }
                            let avoided = child.avoided_ports.entry(other.edge).or_default();
                            let ports = if other_source { &mut avoided.source } else { &mut avoided.target };
                            if !ports.contains(&to.2) {
                                ports.push(to.2);
                            }
                            if !changed.contains(&other.edge) {
                                changed.push(other.edge);
                            }
                            child.routed_before.retain(|&(first, then)| (then, first) != (edge, other.edge));
                            if !child.routed_before.contains(&(edge, other.edge)) {
                                child.routed_before.push((edge, other.edge));
                            }
                        }
                    }
                }
                let operation = format!("reroute chain-ports {} at {}", graph.edges[edge].id, graph.nodes[node].id);
                children.push(finish(child, changed, operation));
            }
        }
    }
    children.truncate(limit);
    children
}

/// `search.final_chain_ports`, with `chain_level_children`: a band chain through several nodes takes one common level
/// in one step. A chain is the
/// bands joined at nodes where a band enters one side and a band of its look (`DiagramGraph::chain_partners`) leaves
/// the opposite side, as routed. Its candidate levels are the levels of its bands' ends at those joints; for each level
/// some joint stands off, a child pins every band with an end off it to the port of its side on that level at every
/// joint it has (`AvoidedPorts::source_pin`, `target_pin`) and routes it anew: a band moved at one joint moves at the
/// next too, so the jog does not pass on to the next node. A far end — the end of a band outside the joints — is free:
/// the band keeps its way there by the router's choice, straight where a port of that level opens. A line of another
/// group at a pinned port, or at the port of the level at the far end of a straight band, is moved off it and routed
/// after the band. A level a node has no port at gives no route on the pin: the band is routed as without it, and the
/// child keeps the parent's score.
pub fn chain_whole_children(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, limit: usize) -> Vec<Laying> {
    let mut children = Vec::new();
    if graph.band_chains.is_empty() {
        return children;
    }
    // The level of an end of a route: y on the left and the right, x on the top and the bottom.
    let level = |route: &crate::routing::router::Route, at_source: bool| {
        let (key, point) = if at_source {
            (route.source_port_key, route.points[0])
        } else {
            (route.target_port_key, *route.points.last().expect("a route has points"))
        };
        if key.1 & 1 == 0 { point.1 } else { point.0 }
    };
    // Joints: (band in, band out) at a node, on opposite sides.
    let mut joints: Vec<(usize, usize)> = Vec::new();
    for entry in 0..graph.edges.len() {
        let Some(into) = parent.routes[entry].as_ref() else { continue };
        for &exit in graph.chain_partners(entry, true) {
            let Some(out) = parent.routes[exit].as_ref() else { continue };
            if out.source_port_key.1 == OPPOSITE_SIDE[into.target_port_key.1] {
                joints.push((entry, exit));
            }
        }
    }
    // Chains: the joints that share a band.
    let mut chain_of: Vec<usize> = (0..joints.len()).collect();
    let root = |chain_of: &[usize], mut joint: usize| {
        while chain_of[joint] != joint {
            joint = chain_of[joint];
        }
        joint
    };
    for first in 0..joints.len() {
        for second in first + 1..joints.len() {
            let (one, other) = (joints[first], joints[second]);
            if one.0 == other.0 || one.0 == other.1 || one.1 == other.0 || one.1 == other.1 {
                let (a, b) = (root(&chain_of, first), root(&chain_of, second));
                chain_of[a.max(b)] = a.min(b);
            }
        }
    }
    let mut chains: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (index, &joint) in joints.iter().enumerate() {
        chains.entry(root(&chain_of, index)).or_default().push(joint);
    }
    let route = |edge: usize| parent.routes[edge].as_ref().expect("a joint's bands are routed");
    for chain in chains.values() {
        // One axis: every joint on the left and the right, or every one on the top and the bottom.
        let axes: HashSet<usize> = chain.iter().map(|&(entry, _)| route(entry).target_port_key.1 & 1).collect();
        if axes.len() != 1 {
            continue;
        }
        // The band ends at the joints: (band, at its source).
        let mut ends: Vec<(usize, bool)> = chain.iter().flat_map(|&(entry, exit)| [(entry, false), (exit, true)]).collect();
        ends.sort_unstable();
        ends.dedup();
        let mut levels: Vec<i32> = ends.iter().map(|&(band, at_source)| level(route(band), at_source)).collect();
        levels.sort_unstable();
        levels.dedup();
        if levels.len() < 2 {
            continue;
        }
        for &target in &levels {
            let mut moved: Vec<usize> =
                ends.iter().filter(|&&(band, at_source)| level(route(band), at_source) != target).map(|&(band, _)| band).collect();
            moved.dedup();
            let mut pinned_child = genes.child();
            // The ports the moved bands take: (port key, band, pinned at a joint).
            let mut taken: Vec<((usize, usize, i32), usize, bool)> = Vec::new();
            for &band in &moved {
                let band_route = route(band);
                for at_source in [true, false] {
                    let key = if at_source { band_route.source_port_key } else { band_route.target_port_key };
                    let to = (key.0, key.1, key.2 + target - level(band_route, at_source));
                    let pinned = ends.contains(&(band, at_source));
                    if pinned {
                        let avoided = pinned_child.avoided_ports.entry(band).or_default();
                        let (offsets, pin) = if at_source {
                            (&mut avoided.source, &mut avoided.source_pin)
                        } else {
                            (&mut avoided.target, &mut avoided.target_pin)
                        };
                        offsets.retain(|&offset| offset != to.2);
                        *pin = Some((to.1, to.2));
                    }
                    if pinned || band_route.points.len() == 2 {
                        taken.push((to, band, pinned));
                    }
                }
            }
            // Lines of other groups at the ports the bands take: (line, at its source, port key, band, pinned).
            let mut blockers: Vec<(usize, bool, (usize, usize, i32), usize, bool)> = Vec::new();
            for &(to, band, pinned) in &taken {
                for other in parent.routes.iter().flatten() {
                    if graph.edges[other.edge].group == graph.edges[band].group || moved.contains(&other.edge) {
                        continue;
                    }
                    for (other_source, other_key) in [(true, other.source_port_key), (false, other.target_port_key)] {
                        if other_key == to {
                            blockers.push((other.edge, other_source, to, band, pinned));
                        }
                    }
                }
            }
            // A line at a port a band takes leaves it and is routed after the band; a second child leaves the lines at
            // the far ends where they are, the band there taking another port.
            let at_far_end = blockers.iter().any(|blocker| !blocker.4);
            for clear_far in [true, false] {
                if !clear_far && !at_far_end {
                    continue;
                }
                let mut child = pinned_child.clone();
                let mut changed = moved.clone();
                for &(line, at_source, to, band, pinned) in &blockers {
                    if !pinned && !clear_far {
                        continue;
                    }
                    let avoided = child.avoided_ports.entry(line).or_default();
                    let ports = if at_source { &mut avoided.source } else { &mut avoided.target };
                    if !ports.contains(&to.2) {
                        ports.push(to.2);
                    }
                    if !changed.contains(&line) {
                        changed.push(line);
                    }
                    child.routed_before.retain(|&(first, then)| (then, first) != (band, line));
                    if !child.routed_before.contains(&(band, line)) {
                        child.routed_before.push((band, line));
                    }
                }
                let names: Vec<&str> = moved.iter().map(|&band| graph.edges[band].id.as_str()).collect();
                let kept = if clear_far { "" } else { ", far ends kept" };
                let operation = format!("reroute chain-ports {} at level {target}{kept}", names.join("+"));
                children.push(finish(child, changed, operation));
            }
        }
    }
    children.truncate(limit);
    children
}

type SidePair = (usize, usize, ((usize, usize), [(bool, i32); 2], usize));

/// The children of `reroute swap-ports` for these pairs: see `reroute_swap_ports`.
fn swap_children(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, pairs: &[SidePair], random: &mut Random, limit: usize) -> Vec<Laying> {
    random
        .shuffled(pairs)
        .into_iter()
        .take(limit)
        .map(|(first, second, ((node, side), ports, behind))| {
            let mut child = genes.child();
            let mut changed = Vec::new();
            let mut avoid = |child: &mut Laying, edge: usize, at_source: bool, offset: i32| {
                let avoided = child.avoided_ports.entry(edge).or_default();
                let ports = if at_source { &mut avoided.source } else { &mut avoided.target };
                if !ports.contains(&offset) {
                    ports.push(offset);
                }
                if !changed.contains(&edge) {
                    changed.push(edge);
                }
            };
            let ahead = if behind == first { second } else { first };
            let (behind_end, ahead_end) = if behind == first { (ports[0], ports[1]) } else { (ports[1], ports[0]) };
            let swapped = [graph.edges[first].group, graph.edges[second].group];
            let mut blockers = Vec::new();
            for route in parent.routes.iter().flatten() {
                let group = graph.edges[route.edge].group;
                for (at_source, key) in [(true, route.source_port_key), (false, route.target_port_key)] {
                    if (key.0, key.1) != (node, side) || (key.2 != behind_end.1 && key.2 != ahead_end.1) {
                        continue;
                    }
                    // Each line of the two groups leaves the port it took; a line of another group at the port the
                    // line ahead moves to, going the other way — an exit where it enters —, would close that port to
                    // it: it leaves both ports.
                    let own = (group == swapped[0] && key.2 == ports[0].1) || (group == swapped[1] && key.2 == ports[1].1);
                    let blocks = !swapped.contains(&group) && key.2 == behind_end.1 && at_source != ahead_end.0;
                    if own {
                        // It keeps its path over the hubs, on the other port: both ports lead to one hub.
                        let other = if key.2 == behind_end.1 { ahead_end.1 } else { behind_end.1 };
                        child.moved_ports.push((route.edge, key, (node, side, other)));
                    } else if blocks {
                        avoid(&mut child, route.edge, at_source, behind_end.1);
                        avoid(&mut child, route.edge, at_source, ahead_end.1);
                        blockers.push(route.edge);
                    }
                }
            }
            // The line ahead is routed before the lines it moves, the line behind just before it.
            for pair in blockers.iter().map(|&blocker| (ahead, blocker)).chain([(behind, ahead)]) {
                child.routed_before.retain(|&(first, then)| (then, first) != pair);
                if !child.routed_before.contains(&pair) {
                    child.routed_before.push(pair);
                }
            }
            // A line that leaves the node and turns outward again past its run along the side takes the rail
            // farther out by the "left edge" rule; split at its source, its first turn takes the rail nearer to the
            // node. A line that enters the node takes that rail by the rule itself.
            if behind_end.0 && !child.split_at_source.contains(&behind) {
                child.split_at_source.push(behind);
                child.split_at_source.sort_unstable();
            }
            let operation = format!("reroute swap-ports {} {}", graph.edges[first].id, graph.edges[second].id);
            finish(child, changed, operation)
        })
        .collect()
}

/// Fan member side facing the shared node: members in a column right of the shared node — left (2),
/// left of it — right (0); in a row below — top (3), above — bottom (1). Not in a line or not opposite — none.
/// A row of members beside the rows a tall shared node covers is not opposite it.
fn fan_facing_side(graph: &DiagramGraph, fan: &crate::graph::Fan, row: &[i32], column: &[i32]) -> Option<Side> {
    let rows: Vec<i32> = fan.members.iter().map(|&member| row[member]).collect();
    let columns: Vec<i32> = fan.members.iter().map(|&member| column[member]).collect();
    let common = fan.common_node;
    if columns.iter().all(|&value| value == columns[0]) && columns[0] != column[common] {
        return Some(if columns[0] > column[common] { LEFT } else { RIGHT });
    }
    let below = graph.rows_apart(row, common, fan.members[0]);
    if rows.iter().all(|&value| value == rows[0]) && below != 0 {
        return Some(if below > 0 { UP } else { DOWN });
    }
    None
}

/// One target side for a fan: branches get all sides forbidden except the chosen one.
fn reroute_fan_side(
    graph: &DiagramGraph,
    genes: &Laying,
    fan: usize,
    parent: &EvaluationSummary,
    random: &mut Random,
    limit: usize,
) -> Vec<Laying> {
    let fan_data = &graph.fans[fan];
    let at_targets = fan_data.direction == FanDirection::Outgoing;
    let mut counts = [0usize; SIDES];
    for &edge in &fan_data.edges {
        if let Some(route) = &parent.routes[edge] {
            counts[if at_targets {
                route.target_side
            } else {
                route.source_side
            }] += 1;
        }
    }
    let mut by_count: Vec<usize> = (0..SIDES).filter(|&side| counts[side] > 0).collect();
    by_count.sort_by_key(|&side| std::cmp::Reverse(counts[side]));
    // Sides with the reason they are offered: facing the shared node, used by branches now, any other.
    let mut choices: Vec<(usize, &str)> = fan_facing_side(graph, fan_data, &genes.row, &genes.column)
        .into_iter()
        .map(|side| (side, "facing"))
        .collect();
    let used: Vec<(usize, &str)> = by_count.into_iter().map(|side| (side, "used")).collect();
    let others: Vec<(usize, &str)> = random.shuffled(&[RIGHT, DOWN, LEFT, UP]).into_iter().map(|side| (side, "other")).collect();
    for (side, reason) in used.into_iter().chain(others) {
        if !choices.iter().any(|&(chosen, _)| chosen == side) {
            choices.push((side, reason));
        }
    }
    let end = if at_targets { "targets" } else { "sources" };
    // A fan routed as one tree also tries the other sides of its shared node: the gene names the side its tree takes.
    let hub_sides: Vec<Laying> = match genes.fan_hub_sides.get(&fan) {
        Some(&current) => (0..=SEPARATE_LINES)
            .filter(|&side| side != current % NEAREST_FIRST)
            .take(limit)
            .map(|side| {
                let mut child = genes.child();
                child.fan_hub_sides.insert(fan, side);
                finish(child, fan_data.edges.clone(), format!("reroute fan-side {} {side} at hub", fan_data.id))
            })
            .collect(),
        None => Vec::new(),
    };
    let at_ends: Vec<Laying> = choices
        .into_iter()
        .take(limit)
        .map(|(side, reason)| {
            let mut child = genes.child();
            for &edge in &fan_data.edges {
                let avoided = child.avoided_sides.entry(edge).or_default();
                let others: Vec<usize> = (0..SIDES).filter(|&other| other != side).collect();
                if at_targets {
                    avoided.incoming = others;
                } else {
                    avoided.outgoing = others;
                }
            }
            finish(
                child,
                fan_data.edges.clone(),
                format!("reroute fan-side {} {side} {reason} at {end}", fan_data.id),
            )
        })
        .collect();
    if hub_sides.is_empty() {
        return at_ends;
    }
    // The ends' sides and the hub's in turn, as many as the limit allows.
    let mut out = Vec::new();
    let (mut ends, mut hubs) = (at_ends.into_iter(), hub_sides.into_iter());
    while out.len() < limit {
        match (ends.next(), hubs.next()) {
            (None, None) => break,
            (end, hub) => out.extend(end.into_iter().chain(hub)),
        }
    }
    out.truncate(limit);
    out
}

/// The relations of a bundle's `port` or `side` defect onto the side the bundle takes — of the shared node for `port`, of
/// their ends for `side`: every other side of that node forbidden to them, and the side forbidden to the relations
/// that hold it the other way, so no entry and exit meet at one port. Those relations are routed anew with them.
fn reroute_free_side(graph: &DiagramGraph, genes: &Laying, parent: &EvaluationSummary, defect: &Defect) -> Option<Laying> {
    let (Some(side), Some(&hub)) = (defect.side, defect.nodes.first()) else {
        return None;
    };
    let at_hub = defect.kind == crate::score::DefectKind::Bundle(crate::score::BundleSign::Port);
    let others: Vec<usize> = (0..SIDES).filter(|&other| other != side).collect();
    let mut child = genes.child();
    let mut changed: Vec<usize> = Vec::new();
    let mut freed: Vec<usize> = Vec::new();
    for &edge in &defect.edges {
        let data = &graph.edges[edge];
        let outgoing = data.source == hub;
        // The node the side is wanted at, and whether the relation leaves it.
        let (node, leaves) = if at_hub {
            (hub, outgoing)
        } else {
            (if outgoing { data.target } else { data.source }, !outgoing)
        };
        let avoided = child.avoided_sides.entry(edge).or_default();
        if leaves {
            avoided.outgoing = others.clone();
        } else {
            avoided.incoming = others.clone();
        }
        changed.push(edge);
        for route in parent.routes.iter().flatten().filter(|route| !defect.edges.contains(&route.edge)) {
            let foreign = &graph.edges[route.edge];
            let holds = if leaves {
                foreign.target == node && route.target_side == side
            } else {
                foreign.source == node && route.source_side == side
            };
            if !holds || changed.contains(&route.edge) {
                continue;
            }
            let avoided = child.avoided_sides.entry(route.edge).or_default();
            let sides = if leaves { &mut avoided.incoming } else { &mut avoided.outgoing };
            if !sides.contains(&side) {
                sides.push(side);
            }
            changed.push(route.edge);
            freed.push(route.edge);
        }
    }
    let names = |edges: &[usize]| edges.iter().map(|&edge| graph.edges[edge].id.as_str()).collect::<Vec<_>>().join(",");
    let operation = format!(
        "reroute free-side {side} at {} {} off {}",
        if at_hub { "hub" } else { "ends" },
        names(&defect.edges),
        if freed.is_empty() { "-".to_string() } else { names(&freed) }
    );
    Some(finish(child, changed, operation))
}

/// More room for lines: extra rails in a corridor next to the nodes.
fn add_rails(
    graph: &DiagramGraph,
    genes: &Laying,
    nodes: &[usize],
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Laying> {
    let mut corridors = Vec::new();
    for &node in nodes {
        corridors.push((Axis::Right, genes.column[node]));
        corridors.push((Axis::Right, genes.column[node] + 1));
        corridors.push((Axis::Down, genes.row[node]));
        corridors.push((Axis::Down, genes.row[node] + 1));
    }
    let mut out = Vec::new();
    let mut seen = HashSet::default();
    for (axis, index) in random.shuffled(&corridors) {
        if !seen.insert((axis, index)) {
            continue;
        }
        let mut child = genes.child();
        let rails = child.rails_mut(axis);
        while rails.len() <= index as usize {
            rails.push(0);
        }
        if rails[index as usize] >= settings.max_extra_rails {
            continue;
        }
        rails[index as usize] +=
            random.between(settings.inserted_rails[0], settings.inserted_rails[1]);
        let axis_name = if axis == Axis::Right { "X" } else { "Y" };
        out.push(finish(
            child,
            (0..graph.edges.len()).collect(),
            format!("reroute rails+ {axis_name}{index}"),
        ));
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// Less room for lines: a random corridor with added rails loses one to three of them.
fn drop_rails(graph: &DiagramGraph, genes: &Laying, random: &mut Random) -> Option<Laying> {
    let extras: Vec<(Axis, usize)> = [(Axis::Right, &genes.extra_column_rails), (Axis::Down, &genes.extra_row_rails)]
        .into_iter()
        .flat_map(|(axis, rails)| rails.iter().enumerate().filter(|(_, rails)| **rails > 0).map(move |(index, _)| (axis, index)))
        .collect();
    if extras.is_empty() {
        return None;
    }
    let (axis, index) = *random.pick(&extras);
    let mut child = genes.child();
    let rails = child.rails_mut(axis);
    rails[index] = (rails[index] - random.between(1, 3)).max(0);
    let axis_name = if axis == Axis::Right { "X" } else { "Y" };
    Some(finish(
        child,
        (0..graph.edges.len()).collect(),
        format!("reroute rails- {axis_name}{index}"),
    ))
}

/// The trunk of every fan tree among the defect's relations moved over: for each fan routed as one tree — not a block,
/// not split —, a child for each offset from 1 to `search.trunk_offset_max` rails, the fan's relations routed anew.
fn trunk_children(graph: &DiagramGraph, genes: &Laying, defect: &Defect, settings: &SearchSettings) -> Vec<Laying> {
    let mut fans: Vec<usize> = defect.edges.iter().filter_map(|&edge| graph.edges[edge].fan).collect();
    fans.sort_unstable();
    fans.dedup();
    let mut out = Vec::new();
    for fan in fans.into_iter().filter(|&fan| !crate::blocks::is_block(graph, genes, fan) && !genes.is_fan_split(fan)) {
        for rails in 1..=settings.trunk_offset_max {
            if genes.trunk_offsets.get(&fan) == Some(&rails) {
                continue;
            }
            let mut child = genes.child();
            child.trunk_offsets.insert(fan, rails);
            out.push(finish(child, graph.fans[fan].edges.clone(), format!("reroute trunk {} +{rails}", graph.fans[fan].id)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fan routed as one tree: `reroute fan-side` also offers the other hub sides, and `reroute near` on a relation
    /// of the fan drops the hub side, so the tree tries every side again.
    #[test]
    fn rerouting_a_fan_tree_varies_or_drops_its_hub_side() {
        let json = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
            "containers":[{"id":"box","label":"Box","contains":["a"]}],
            "fans":[{"id":"in"}],
            "relations":[{"from":"a","to":"hub","fan":"in"},{"from":"b","to":"hub","fan":"in"},{"from":"c","to":"hub","fan":"in"}]}"#;
        let settings = crate::settings::Settings::for_tests();
        let spec = crate::spec::tests::spec_from_json(json);
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        genes.row = vec![2, 0, 2, 4];
        genes.column = vec![3, 0, 0, 0];
        genes.split_fans.clear();
        genes.loose_fans.clear();
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
        genes.fan_hub_sides.clone_from(&evaluation.fan_hub_sides);
        let current = genes.fan_hub_sides[&0];
        let parent = evaluation.summary();
        let sides = reroute(&graph, &genes, &parent, Reroute::FanSide(0), &mut Random::new(1), &settings.search, 12);
        let hub_sides: Vec<u8> = sides
            .iter()
            .filter(|child| child.operation.ends_with("at hub"))
            .map(|child| child.fan_hub_sides[&0])
            .collect();
        assert!(!hub_sides.is_empty() && !hub_sides.contains(&(current % NEAREST_FIRST)), "{hub_sides:?}");
        let near = reroute(&graph, &genes, &parent, Reroute::Near(&[1]), &mut Random::new(1), &settings.search, 2);
        assert!(!near.is_empty() && near.iter().all(|child| child.fan_hub_sides.is_empty()));
    }
}
