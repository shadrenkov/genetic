//! The moves of the search. Each move returns 0..K children — valid ones only. A child is a copy of the genes with a
//! change and a list of changed relations: their routes are routed anew.
//!
//! The moves are driven by the parent's defects (`apply_mutation`), or random. After the search the winner tries
//! compactions from every side and `refold`: the content of one frame — a cell of the grid or a container of the
//! author — laid out anew as a whole. A child frame goes under or beside a sibling unit, or the units of the frame are
//! wrapped into another number of columns or rows in their reading order. The rows or columns this needs are inserted
//! past the frame; the lines it frees disappear in the same step, and a variant also packs the layout toward the top
//! or the left, so the gain of the new shape — a column fewer for a row more — is seen at once. Every relation is
//! routed anew.

use crate::evaluation::EvaluationSummary;
use crate::bundles::{block_fans, block_of_node, is_block};
use crate::genes::{ALL_ROUTING_ORDERS, AvoidedSides, Genes, NEAREST_FIRST, SEPARATE_LINES};
use crate::graph::{DiagramGraph, FanDirection};
use crate::placement::{accept, placement_is_valid, squeeze_empty_lines};
use crate::random::Random;
use crate::score::Defect;
use crate::settings::SearchSettings;
use crate::sizes::container_slot_rect;
use crate::slots::{Axis, DOWN, LEFT, OPPOSITE_SIDE, RIGHT, SIDES, Side, UP, side_axis, side_step};
use std::collections::BTreeMap;
use crate::hashing::HashSet;

/// A child with the relations it routes anew and the name of its move.
fn finish(mut child: Genes, changed_edges: Vec<usize>, operation: String) -> Genes {
    child.changed_edges = changed_edges;
    child.operation = operation;
    child
}

/// The weights of `local_cost`: a primary relation counts this many times a secondary one; a relation running backward
/// costs this many slots more, and one neither in a row nor in a column of its ends `OFF_LINE_SLOTS` more.
const PRIMARY_WEIGHT: f64 = 2.0;
const BACKWARD_SLOTS: f64 = 3.0;
const OFF_LINE_SLOTS: f64 = 1.5;

/// Rough estimate of a node position: relation length in slots, reverse direction, alignment with a neighbour's row.
fn local_cost(graph: &DiagramGraph, genes: &Genes, node: usize) -> f64 {
    let mut cost = 0.0;
    for &edge in graph.outgoing_edges[node]
        .iter()
        .chain(&graph.incoming_edges[node])
    {
        let edge = &graph.edges[edge];
        // Rows between the nearest rows the two nodes cover.
        let row_delta = graph.rows_apart(&genes.row, edge.source, edge.target).abs() as f64;
        let column_delta = (genes.column[edge.target] - genes.column[edge.source]) as f64;
        let weight = if edge.primary { PRIMARY_WEIGHT } else { 1.0 };
        cost += weight * (row_delta + column_delta.abs());
        if column_delta < 0.0 {
            cost += weight * BACKWARD_SLOTS;
        }
        if row_delta != 0.0 && column_delta != 0.0 {
            cost += weight * OFF_LINE_SLOTS;
        }
    }
    cost
}

/// What `move_unit` moves as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// A node. A node of a fan block moves with its block.
    Node(usize),
    /// A fan block.
    Fan(usize),
    /// A container with every node in it.
    Container(usize),
    /// A rigid group: the nodes of strict flows in the slots the spec fixes, or a tall node with the slots it covers.
    Group(usize),
}

/// Where `move_unit` may put a node or a tall node. A fan block, a container and a group of strict flows shift by a
/// slot — the goal `near` — whatever is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goals {
    /// `near` — a neighbouring slot; `line` — the row or column of a linked neighbour; `flow` — the slot before a
    /// target or after a source; `centre` — the neighbours' barycentre.
    Slots,
    /// `trade` — the slot of a node of the same container in the same row or column; for a tall node — the slots
    /// beside, above or under it that hold as many slots as it covers.
    Trade,
    /// Every goal.
    All,
}

/// Puts the nodes of a unit into new slots; a foreign node standing in a new slot goes to the old slot of the unit's
/// node that took its place; if that slot is taken by the unit too — to the old slot of the node that took it, and so
/// on down to a slot the unit freed. Returns the displaced nodes; None if one of them is `fixed`.
fn relocate(
    genes: &Genes,
    child: &mut Genes,
    unit: &[usize],
    slots: &[(i32, i32)],
    fixed: &dyn Fn(usize) -> bool,
) -> Option<Vec<usize>> {
    let old_slots: Vec<(i32, i32)> = unit.iter().map(|&node| (genes.row[node], genes.column[node])).collect();
    let mut displaced = Vec::new();
    for (index, &slot) in slots.iter().enumerate() {
        if old_slots.contains(&slot) {
            continue;
        }
        let Some(occupant) = genes.node_at(slot.0, slot.1) else {
            continue;
        };
        if fixed(occupant) {
            return None;
        }
        let (mut row, mut column) = old_slots[index];
        let mut steps = 0;
        while let Some(next) = slots.iter().position(|&taken| taken == (row, column)) {
            (row, column) = old_slots[next];
            steps += 1;
            if steps > slots.len() {
                return None;
            }
        }
        child.row[occupant] = row;
        child.column[occupant] = column;
        displaced.push(occupant);
    }
    for (&node, &slot) in unit.iter().zip(slots) {
        child.row[node] = slot.0;
        child.column[node] = slot.1;
    }
    Some(displaced)
}

/// A unit carried into new slots — the common step of `move_unit` and `place_fan`: displaced
/// nodes go to the slots the unit freed, the layout is normalized and checked. With `repair` a child that broke the
/// flow order is repaired. Returns the child, the displaced nodes and whether a repair happened.
fn carry(
    graph: &DiagramGraph,
    genes: &Genes,
    mut child: Genes,
    unit: &[usize],
    slots: &[(i32, i32)],
    fixed: &dyn Fn(usize) -> bool,
    repair: bool,
) -> Option<(Genes, Vec<usize>, bool)> {
    let displaced = relocate(genes, &mut child, unit, slots, fixed)?;
    child.normalize();
    if repair {
        let (child, repaired) = accept(graph, child)?;
        Some((child, displaced, repaired))
    } else {
        use crate::evaluation::stats;
        let valid = placement_is_valid(graph, &child);
        stats::add(if valid { &stats::BUILT_VALID } else { &stats::BUILT_INVALID }, 1);
        valid.then_some((child, displaced, false))
    }
}

/// A tall node — the rigid group of a node with the slots it covers — carried to a new top slot. The slots it takes
/// and the slots it leaves are paired from the top, so the nodes of the taken slots keep their order in the freed
/// ones: nodes of one slot, and a tall node that stands in the taken slots whole. A fan block and a group of strict
/// flows are never displaced. Returns the child, the displaced nodes and whether a flow repair happened.
fn carry_tall(graph: &DiagramGraph, genes: &Genes, group: usize, top: (i32, i32)) -> Option<(Genes, Vec<usize>, bool)> {
    let members = &graph.rigid_groups[group].nodes;
    let old_slots: Vec<(i32, i32)> = members.iter().map(|&node| (genes.row[node], genes.column[node])).collect();
    let slots: Vec<(i32, i32)> = (0..members.len() as i32).map(|below| (top.0 + below, top.1)).collect();
    let taken = slots.iter().filter(|slot| !old_slots.contains(slot));
    let freed = old_slots.iter().filter(|slot| !slots.contains(slot));
    let mut child = genes.child();
    let mut displaced = Vec::new();
    for (&taken, &freed) in taken.zip(freed) {
        let Some(occupant) = genes.node_at(taken.0, taken.1) else {
            continue;
        };
        if block_of_node(graph, genes, occupant).is_some()
            || graph.rigid_of_node[occupant].is_some_and(|other| other < graph.strict_groups)
        {
            return None;
        }
        (child.row[occupant], child.column[occupant]) = freed;
        displaced.push(occupant);
    }
    for (&node, &slot) in members.iter().zip(&slots) {
        (child.row[node], child.column[node]) = slot;
    }
    child.normalize();
    let (child, repaired) = accept(graph, child)?;
    Some((child, displaced, repaired))
}

/// The tall node a node stands in as its top or as a covered slot: the rigid group of that tall node. None for a
/// node of one slot and for a node of a strict flow.
fn tall_group(graph: &DiagramGraph, node: usize) -> Option<usize> {
    graph.rigid_of_node[node].filter(|&group| group >= graph.strict_groups)
}

/// The top slot a tall node takes to trade places with a node of one slot: beside it, the node's column in the
/// tall node's own rows; right above or under it in one column, a step over the node. None when the two stand
/// otherwise.
fn tall_trade_top(graph: &DiagramGraph, genes: &Genes, node: usize, tall: usize) -> Option<(i32, i32)> {
    let (row, column) = (genes.row[node], genes.column[node]);
    let (top, span) = (genes.row[tall], graph.span_of(tall));
    if genes.column[tall] != column {
        (top..top + span).contains(&row).then_some((top, column))
    } else if row == top - 1 {
        Some((top - 1, column))
    } else if row == top + span {
        Some((top + 1, column))
    } else {
        None
    }
}

/// Top slots a tall node may go to, with the goal that proposed each: the goals of `node_targets` read by the rows
/// the node covers. `line` — a covered row, the middle one first, on the row of a neighbour's side ports, the
/// neighbour's column, and the slots right under and over the neighbour; `flow` — the same rows in the column before
/// a target or after a source; `trade` — the same rows of every other column, a step over the node above or under
/// it, and the slots of a tall node of the same height.
fn tall_targets(graph: &DiagramGraph, genes: &Genes, node: usize, goals: Goals) -> Vec<((i32, i32), &'static str)> {
    let (start_row, start_column) = (genes.row[node], genes.column[node]);
    let span = graph.span_of(node);
    let middle = (span - 1) / 2;
    let port_row = |other: usize| genes.row[other] + (graph.span_of(other) - 1) / 2;
    let offsets: Vec<i32> = std::iter::once(middle).chain((0..span).filter(|&offset| offset != middle)).collect();
    let mut targets: Vec<((i32, i32), &'static str)> = Vec::new();
    let mut add_target = |row: i32, column: i32, goal: &'static str| {
        if (row, column) != (start_row, start_column) && !targets.iter().any(|&(slot, _)| slot == (row, column)) {
            targets.push(((row, column), goal));
        }
    };
    if goals != Goals::Trade {
        for (dr, dc) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            add_target(start_row + dr, start_column + dc, "near");
        }
        let mut neighbours = Vec::new();
        for &edge in graph.outgoing_edges[node].iter().chain(&graph.incoming_edges[node]) {
            let edge = &graph.edges[edge];
            let neighbour = if edge.source == node { edge.target } else { edge.source };
            neighbours.push(neighbour);
            let (row, column) = (genes.row[neighbour], genes.column[neighbour]);
            for &offset in &offsets {
                add_target(port_row(neighbour) - offset, start_column, "line");
            }
            add_target(start_row, column, "line");
            add_target(row + graph.span_of(neighbour), column, "line");
            add_target(row - span, column, "line");
            let side = if edge.source == node { column - 1 } else { column + 1 };
            for &offset in &offsets {
                add_target(port_row(neighbour) - offset, side, "flow");
            }
        }
        if !neighbours.is_empty() {
            let count = neighbours.len() as f64;
            let mean_row = (neighbours.iter().map(|&n| port_row(n) as f64).sum::<f64>() / count).round() as i32;
            let mean_column = (neighbours.iter().map(|&n| genes.column[n] as f64).sum::<f64>() / count).round() as i32;
            add_target(mean_row - middle, mean_column, "centre");
        }
    }
    if goals != Goals::Slots {
        let mut columns = genes.column.clone();
        columns.sort_unstable();
        columns.dedup();
        for column in columns {
            add_target(start_row, column, "trade");
        }
        if let Some(above) = genes.node_at(start_row - 1, start_column) {
            add_target(start_row - graph.span_of(graph.owner_of(above)), start_column, "trade");
        }
        if let Some(below) = genes.node_at(start_row + span, start_column) {
            add_target(start_row + graph.span_of(below), start_column, "trade");
        }
        for other in 0..graph.real_nodes {
            if other != node && graph.span_of(other) == span && tall_group(graph, other).is_some() {
                add_target(genes.row[other], genes.column[other], "trade");
            }
        }
    }
    targets
}

/// Relations routed anew after a move: those of the moved nodes; after a flow repair — all.
fn rerouted(graph: &DiagramGraph, moved: &[usize], repaired: bool) -> Vec<usize> {
    if repaired { (0..graph.edges.len()).collect() } else { graph.edges_touching(moved) }
}

fn flow_text(repaired: bool) -> &'static str {
    if repaired { " +flow" } else { "" }
}

/// ` ⇄ a,b` for displaced nodes, in node order; a tall node is named once.
fn displaced_text(graph: &DiagramGraph, displaced: &[usize]) -> String {
    if displaced.is_empty() {
        return String::new();
    }
    let mut nodes: Vec<usize> = displaced.iter().map(|&node| graph.owner_of(node)).collect();
    nodes.sort_unstable();
    nodes.dedup();
    format!(" ⇄ {}", nodes.iter().map(|&node| graph.nodes[node].id.as_str()).collect::<Vec<_>>().join(","))
}

/// Slots a node may go to, with the goal that proposed each: the first goal to name a slot keeps it.
fn node_targets(graph: &DiagramGraph, genes: &Genes, node: usize, goals: Goals) -> Vec<((i32, i32), &'static str)> {
    let (start_row, start_column) = (genes.row[node], genes.column[node]);
    let mut targets: Vec<((i32, i32), &'static str)> = Vec::new();
    let mut add_target = |row: i32, column: i32, goal: &'static str| {
        if (row, column) != (start_row, start_column) && !targets.iter().any(|&(slot, _)| slot == (row, column)) {
            targets.push(((row, column), goal));
        }
    };
    if goals != Goals::Trade {
        for (dr, dc) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            add_target(start_row + dr, start_column + dc, "near");
        }
        let mut neighbours = Vec::new();
        for &edge in graph.outgoing_edges[node].iter().chain(&graph.incoming_edges[node]) {
            let edge = &graph.edges[edge];
            let neighbour = if edge.source == node { edge.target } else { edge.source };
            neighbours.push(neighbour);
            add_target(genes.row[neighbour], start_column, "line");
            add_target(start_row, genes.column[neighbour], "line");
            // Flow side: source left of target.
            if edge.source == node {
                add_target(genes.row[neighbour], genes.column[neighbour] - 1, "flow");
            } else {
                add_target(genes.row[neighbour], genes.column[neighbour] + 1, "flow");
            }
        }
        if !neighbours.is_empty() {
            let count = neighbours.len() as f64;
            let mean_row = (neighbours.iter().map(|&n| genes.row[n] as f64).sum::<f64>() / count).round() as i32;
            let mean_column = (neighbours.iter().map(|&n| genes.column[n] as f64).sum::<f64>() / count).round() as i32;
            add_target(mean_row, mean_column, "centre");
        }
    }
    if goals != Goals::Slots {
        for other in 0..graph.nodes.len() {
            if other != node
                && graph.nodes[other].container == graph.nodes[node].container
                && block_of_node(graph, genes, other).is_none()
                && match tall_group(graph, other) {
                    None => {
                        graph.rigid_of_node[other].is_none()
                            && (genes.column[other] == start_column || genes.row[other] == start_row)
                    }
                    // A tall node beside the node or right above or under it.
                    Some(_) => other < graph.real_nodes && tall_trade_top(graph, genes, node, other).is_some(),
                }
            {
                add_target(genes.row[other], genes.column[other], "trade");
            }
        }
    }
    targets
}

/// A child of `move_unit` for one target slot: the genes, the moved nodes, whether a flow repair happened, and the
/// operation name.
type Carried = (Genes, Vec<usize>, bool, String);

/// The children of a node or a tall node for its target slots. They are ranked by a rough estimate of the moved
/// nodes' relations and the best `limit` stay; `Goals::Trade` alone takes random targets, twice the limit at most,
/// with no ranking.
fn ranked_children(
    graph: &DiagramGraph,
    genes: &Genes,
    targets: Vec<((i32, i32), &'static str)>,
    goals: Goals,
    random: &mut Random,
    limit: usize,
    build: &dyn Fn((i32, i32), &'static str) -> Option<Carried>,
) -> Vec<Genes> {
    let ranked = goals != Goals::Trade;
    let targets = if ranked { targets } else { random.shuffled(&targets).into_iter().take(limit * 2).collect() };
    let mut scored: Vec<(Genes, f64)> = Vec::new();
    for (slot, goal) in targets {
        let Some((child, moved, repaired, operation)) = build(slot, goal) else {
            continue;
        };
        let gain = if ranked {
            let cost = |genes: &Genes| moved.iter().map(|&moved_node| local_cost(graph, genes, moved_node)).sum::<f64>();
            cost(genes) - cost(&child) + random.next_fraction() * 0.5
        } else {
            0.0
        };
        let changed = rerouted(graph, &moved, repaired);
        scored.push((finish(child, changed, operation), gain));
        if !ranked && scored.len() >= limit {
            break;
        }
    }
    if ranked {
        scored.sort_by(|first, second| second.1.total_cmp(&first.1));
    }
    scored.into_iter().take(limit).map(|(child, _)| child).collect()
}

/// Unit move — the unified move: a unit goes to target slots, and the nodes of the taken slots go to the slots the
/// unit freed. A unit is a node outside fan blocks, a whole fan block or a whole container.
///
/// A node has the goals of `Goals`; its children are ranked by a rough estimate of the moved nodes' relations —
/// length in slots, reverse direction, alignment — and the best `limit` stay. `Goals::Trade` alone tries random
/// partners instead. A tall node — a node with the slots it covers — has the same goals, read by its rows
/// (`tall_targets`), and the same ranking; a node of one slot aimed at a slot of a tall node trades places with it.
/// A fan block, a container and a group of strict flows shift by a slot to a random side; the places of a block
/// beside its shared node are the `place_fan` move. A shifted block is repaired for flow order.
///
/// Operation names: `move_unit <goal> node|fan|container|group …`; the goal is `near`, `line`, `flow`, `centre` or
/// `trade`.
pub fn move_unit(
    graph: &DiagramGraph,
    genes: &Genes,
    unit: Unit,
    goals: Goals,
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
    // A node of a rigid group moves only with its group; a node of a fan block — with its block. A tall node in a
    // fan block moves with the block, its covered slots along.
    let unit = match unit {
        Unit::Node(node) => match graph.rigid_of_node[node] {
            Some(group) if group < graph.strict_groups => Unit::Group(group),
            Some(group) => block_of_node(graph, genes, graph.owner_of(node)).map_or(Unit::Group(group), Unit::Fan),
            None => block_of_node(graph, genes, node).map_or(unit, Unit::Fan),
        },
        other => other,
    };
    // Nodes a node of one slot and a group of strict flows never displace: those of a fan block or a rigid group.
    let held = |other: usize| block_of_node(graph, genes, other).is_some() || graph.rigid_of_node[other].is_some();
    match unit {
        Unit::Node(node) => {
            let tall_nodes = graph.rigid_groups.len() > graph.strict_groups;
            let targets = node_targets(graph, genes, node, goals);
            let id = &graph.nodes[node].id;
            ranked_children(graph, genes, targets, goals, random, limit, &|slot, goal| {
                // A slot of a tall node: the two trade places, the tall node moving as a whole.
                let tall = if tall_nodes { genes.node_at(slot.0, slot.1).map(|other| graph.owner_of(other)) } else { None };
                if let Some(tall) = tall
                    && let Some(group) = tall_group(graph, tall)
                {
                    let top = tall_trade_top(graph, genes, node, tall)?;
                    let (child, displaced, repaired) = carry_tall(graph, genes, group, top)?;
                    let line = if genes.column[tall] == genes.column[node] { "column" } else { "row" };
                    let operation =
                        format!("move_unit trade node {id} ⇄ {} {line}{}", graph.nodes[tall].id, flow_text(repaired));
                    let moved = graph.rigid_groups[group].nodes.iter().copied().chain(displaced).collect();
                    return Some((child, moved, repaired, operation));
                }
                let (child, displaced, repaired) = carry(graph, genes, genes.child(), &[node], &[slot], &held, true)?;
                let operation = if goal == "trade" {
                    let other = displaced[0];
                    let line = if genes.column[other] == genes.column[node] { "column" } else { "row" };
                    format!("move_unit trade node {id} ⇄ {} {line}{}", graph.nodes[other].id, flow_text(repaired))
                } else {
                    format!(
                        "move_unit {goal} node {id}→{},{}{}{}",
                        slot.0,
                        slot.1,
                        displaced_text(graph, &displaced),
                        flow_text(repaired)
                    )
                };
                let moved = std::iter::once(node).chain(displaced.iter().copied()).collect();
                Some((child, moved, repaired, operation))
            })
        }
        // A tall node goes where a node of one slot can: its top slot to the slots of `tall_targets`.
        Unit::Group(group) if group >= graph.strict_groups => {
            let members = &graph.rigid_groups[group].nodes;
            let id = &graph.nodes[members[0]].id;
            let targets = tall_targets(graph, genes, members[0], goals);
            ranked_children(graph, genes, targets, goals, random, limit, &|slot, goal| {
                let (child, displaced, repaired) = carry_tall(graph, genes, group, slot)?;
                let operation = format!(
                    "move_unit {goal} group {id}→{},{}{}{}",
                    slot.0,
                    slot.1,
                    displaced_text(graph, &displaced),
                    flow_text(repaired)
                );
                let moved = members.iter().copied().chain(displaced).collect();
                Some((child, moved, repaired, operation))
            })
        }
        Unit::Fan(fan) => {
            let fan_id = &graph.fans[fan].id;
            let line = fan_line(graph, genes, fan);
            // A shift keeps the split of a fan.
            let variants: Vec<(String, Vec<(i32, i32)>)> =
                [("down", 1, 0), ("up", -1, 0), ("right", 0, 1), ("left", 0, -1)]
                    .into_iter()
                    .map(|(side, row, column)| {
                        (
                            format!("move_unit near fan {fan_id} {side}"),
                            line_slots(graph, fan, line.first_row + row, line.first_column + column, line.is_column, line.ascending),
                        )
                    })
                    .collect();
            let mut out = Vec::new();
            for (operation, slots) in random.shuffled(&variants) {
                out.extend(place_fan_block(graph, genes, fan, &slots, operation, false, true));
                if out.len() >= limit {
                    break;
                }
            }
            out
        }
        Unit::Container(container) => {
            let frame = &graph.containers[container];
            let fixed = |other: usize| graph.rigid_of_node[other].is_some();
            shifts(graph, genes, &frame.all_nodes, &format!("container {}", frame.id), &fixed, random, limit)
        }
        Unit::Group(group) => {
            let members = &graph.rigid_groups[group].nodes;
            shifts(graph, genes, members, &format!("group {}", graph.nodes[members[0]].id), &held, random, limit)
        }
    }
}

/// A container or a group of strict flows shifted by a slot to each side in a random order, `limit` children at most;
/// the nodes of the slots it takes go to the slots it freed, none of `fixed`. `name` names the unit in the operation.
fn shifts(
    graph: &DiagramGraph,
    genes: &Genes,
    members: &[usize],
    name: &str,
    fixed: &dyn Fn(usize) -> bool,
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
    let mut out = Vec::new();
    for (dr, dc) in random.shuffled(&[(1, 0), (-1, 0), (0, 1), (0, -1)]) {
        let slots: Vec<(i32, i32)> = members.iter().map(|&member| (genes.row[member] + dr, genes.column[member] + dc)).collect();
        let Some((child, displaced, repaired)) = carry(graph, genes, genes.child(), members, &slots, fixed, true) else {
            continue;
        };
        let operation =
            format!("move_unit near {name} {dr},{dc}{}{}", displaced_text(graph, &displaced), flow_text(repaired));
        let moved: Vec<usize> = members.iter().copied().chain(displaced).collect();
        out.push(finish(child, rerouted(graph, &moved, repaired), operation));
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// Frees a slot: a free one costs nothing; an occupied one moves its node one line further by `step`, recursively, up
/// to `limit` nodes deep. A tall node is pushed whole, each slot it steps into freed the same way. Nodes of `fixed`
/// do not move. Returns the moves (node, slot), the deepest first, or None.
fn free_slot(
    graph: &DiagramGraph,
    child: &Genes,
    slot: (i32, i32),
    depth: usize,
    limit: usize,
    step: &dyn Fn((i32, i32)) -> Option<(i32, i32)>,
    fixed: &[usize],
) -> Option<Vec<(usize, (i32, i32))>> {
    let Some(occupant) = child.node_at(slot.0, slot.1) else {
        return Some(Vec::new());
    };
    if depth >= limit || fixed.contains(&occupant) {
        return None;
    }
    if let Some(group) = tall_group(graph, occupant) {
        let members = &graph.rigid_groups[group].nodes;
        let slot_of = |node: usize| (child.row[node], child.column[node]);
        let mut moves = Vec::new();
        for &member in members {
            let next = step(slot_of(member))?;
            // A slot of the node itself is freed by its own step.
            if !members.iter().any(|&other| slot_of(other) == next) {
                moves.extend(free_slot(graph, child, next, depth + 1, limit, step, fixed)?);
            }
        }
        for &member in members {
            moves.push((member, step(slot_of(member))?));
        }
        return Some(moves);
    }
    let next = step(slot)?;
    let mut moves = free_slot(graph, child, next, depth + 1, limit, step, fixed)?;
    moves.push((occupant, next));
    Some(moves)
}

/// A move that changed node slots leaves the parent's forbidden port sides and ports on the relations it routes anew,
/// and the hub sides of the fans those relations belong to: they were chosen for the old slots. Those the move did not
/// set itself are dropped.
pub fn drop_stale_avoided(graph: &DiagramGraph, parent: &Genes, child: &mut Genes) {
    if parent.row == child.row && parent.column == child.column {
        return;
    }
    let changed = child.changed_edges.clone();
    child
        .avoided_sides
        .retain(|edge, sides| !changed.contains(edge) || parent.avoided_sides.get(edge) != Some(sides));
    child
        .avoided_ports
        .retain(|edge, ports| !changed.contains(edge) || parent.avoided_ports.get(edge) != Some(ports));
    child.routed_before.retain(|pair| {
        !(changed.contains(&pair.0) || changed.contains(&pair.1)) || !parent.routed_before.contains(pair)
    });
    child.fan_hub_sides.retain(|&fan, side| {
        !graph.fans[fan].edges.iter().any(|edge| changed.contains(edge)) || parent.fan_hub_sides.get(&fan) != Some(side)
    });
}

/// `search.final_tree_shapes`: every other shape of every fan the layout routes as one tree — those its genes keep a
/// shape for — gives a child, the fan's relations routed anew in it.
pub fn tree_shape_children(graph: &DiagramGraph, genes: &Genes) -> Vec<Genes> {
    let mut children = Vec::new();
    for (&fan, &current) in &genes.fan_hub_sides {
        for code in crate::hubs::every_tree_shape(graph, genes, fan) {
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

/// Swap two whole containers of one parent: each lands its top-left corner in the other's place.
/// Where a block lacks room, empty rows and columns are inserted across the diagram; compaction removes extras.
pub fn swap_containers(
    graph: &DiagramGraph,
    genes: &Genes,
    first: usize,
    second: usize,
) -> Option<Genes> {
    // A cell of the grid keeps its place: its row and its column are the spec's order.
    if graph.containers[first].area.is_some() || graph.containers[second].area.is_some() {
        return None;
    }
    let (a, b) = (
        container_slot_rect(graph, first, &genes.row, &genes.column),
        container_slot_rect(graph, second, &genes.row, &genes.column),
    );
    let size = |rect: &crate::sizes::SlotRect| {
        (
            rect.last_row - rect.first_row + 1,
            rect.last_column - rect.first_column + 1,
        )
    };
    let ((a_height, a_width), (b_height, b_width)) = (size(&a), size(&b));
    // A's place goes to B: if short — rows and columns after A's end; B's place goes to A — after B's end.
    let rows_at_a = (b_height - a_height).max(0);
    let columns_at_a = (b_width - a_width).max(0);
    let rows_at_b = (a_height - b_height).max(0);
    let columns_at_b = (a_width - b_width).max(0);
    let shift_row = |row: i32| {
        row + if row > a.last_row { rows_at_a } else { 0 }
            + if row > b.last_row { rows_at_b } else { 0 }
    };
    let shift_column = |column: i32| {
        column
            + if column > a.last_column {
                columns_at_a
            } else {
                0
            }
            + if column > b.last_column {
                columns_at_b
            } else {
                0
            }
    };
    let first_members: HashSet<usize> = graph.containers[first].all_nodes.iter().copied().collect();
    let second_members: HashSet<usize> =
        graph.containers[second].all_nodes.iter().copied().collect();
    let mut child = genes.child();
    for node in 0..genes.row.len() {
        let (row, column) = (genes.row[node], genes.column[node]);
        let (from, to) = if first_members.contains(&node) {
            (&a, &b)
        } else if second_members.contains(&node) {
            (&b, &a)
        } else {
            child.row[node] = shift_row(row);
            child.column[node] = shift_column(column);
            continue;
        };
        child.row[node] = shift_row(to.first_row) + row - from.first_row;
        child.column[node] = shift_column(to.first_column) + column - from.first_column;
    }
    child.extra_row_rails.clear();
    child.extra_column_rails.clear();
    child.normalize();
    let (child, _) = accept(graph, child)?;
    let inserted = rows_at_a + columns_at_a + rows_at_b + columns_at_b > 0;
    let operation = format!(
        "random_swap_containers {} {} {}",
        graph.containers[first].id,
        graph.containers[second].id,
        if inserted { "resized" } else { "same size" }
    );
    Some(finish(
        child,
        (0..graph.edges.len()).collect(),
        operation,
    ))
}

/// Pairs of containers of one parent: what `swap_containers` may swap. The cells of the grid are never swapped.
pub fn sibling_containers(graph: &DiagramGraph) -> Vec<(usize, usize)> {
    let free = |container: usize| graph.containers[container].area.is_none();
    (0..graph.containers.len())
        .filter(|&first| free(first))
        .flat_map(|first| (first + 1..graph.containers.len()).map(move |second| (first, second)))
        .filter(|&(first, second)| free(second) && graph.containers[first].parent == graph.containers[second].parent)
        .collect()
}

/// Change of an auto flow's kind: another kind, flow items move in the order of the new kind.
pub fn change_flow_kind(graph: &DiagramGraph, genes: &Genes, random: &mut Random) -> Option<Genes> {
    use crate::flows::{CONCRETE_KINDS, FlowKind, kind_of};
    let auto: Vec<usize> = (0..graph.flows.len())
        .filter(|&flow| graph.flows[flow].kind == FlowKind::Auto)
        .collect();
    if auto.is_empty() {
        return None;
    }
    let flow = *random.pick(&auto);
    let current = kind_of(graph, genes, flow);
    let others: Vec<FlowKind> = CONCRETE_KINDS
        .iter()
        .copied()
        .filter(|kind| *kind != current)
        .collect();
    let kind = *random.pick(&others);
    set_flow_kind(graph, genes, flow, kind)
}

/// An auto flow set to the given kind: flow items move in the order of that kind.
pub fn set_flow_kind(graph: &DiagramGraph, genes: &Genes, flow: usize, kind: crate::flows::FlowKind) -> Option<Genes> {
    use crate::flows::kind_of;
    let mut child = genes.child();
    if child.flow_kinds.len() != graph.flows.len() {
        child.flow_kinds = (0..graph.flows.len())
            .map(|index| kind_of(graph, genes, index))
            .collect();
    }
    child.flow_kinds[flow] = kind;
    let (child, _) = accept(graph, child)?;
    let operation = format!("random_flow_kind {} {}", graph.flows[flow].id, kind.name());
    Some(finish(
        child,
        (0..graph.edges.len()).collect(),
        operation,
    ))
}

/// What the unified `reroute` move is restricted by. The slots stay; relations are routed anew under the restriction.
pub enum Reroute<'a> {
    /// These relations alone, with another seed and order: the baseline of `try`.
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
    /// Every relation anew in each of the other routing orders.
    Orders,
}

/// Reroute — the unified move: the same slots, relations routed anew under a restriction.
/// Operation names: `reroute edges|near|sides|fan-side|rails+|rails- …`; the second word is the restriction.
pub fn reroute(
    graph: &DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    restriction: Reroute,
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Genes> {
    match restriction {
        Reroute::Edges(edges) => reroute_edges(genes, edges, random, limit),
        Reroute::Near(edges) => reroute_near(graph, genes, edges, parent, random, settings, limit),
        Reroute::Sides(edge) => reroute_sides(graph, genes, edge, parent, random, limit),
        Reroute::OtherPort(edge) => reroute_other_port(graph, genes, parent, &[edge], &[], random, limit),
        Reroute::SwapPorts(first, second) => reroute_swap_ports(graph, genes, parent, &[first, second], random, limit),
        Reroute::FanSide(fan) => reroute_fan_side(graph, genes, fan, parent, random, limit),
        Reroute::AddRails(nodes) => add_rails(graph, genes, nodes, random, settings, limit),
        Reroute::DropRails => drop_rails(graph, genes, random).into_iter().collect(),
        Reroute::Orders => reroute_orders(graph, genes),
    }
}

/// The same slots with every relation routed anew in each of the other routing orders: a relation routed earlier may
/// take the port or the room another one needs, and another order lets that one go first.
fn reroute_orders(graph: &DiagramGraph, genes: &Genes) -> Vec<Genes> {
    ALL_ROUTING_ORDERS
        .iter()
        .filter(|&&order| order != genes.routing_order)
        .map(|&order| {
            let mut child = genes.child();
            child.routing_order = order;
            child.changed_edges = (0..graph.edges.len()).collect();
            child.operation = format!("reroute orders {order:?}");
            child
        })
        .collect()
}

/// Relations routed anew with another seed and, except for the first variant, in another order.
fn reroute_edges(genes: &Genes, edges: &[usize], random: &mut Random, limit: usize) -> Vec<Genes> {
    let mut unique_edges: Vec<usize> = Vec::new();
    for &edge in edges {
        if !unique_edges.contains(&edge) {
            unique_edges.push(edge);
        }
    }
    (0..limit)
        .map(|variant| {
            let mut child = genes.child();
            child.routing_seed = random.fork_seed();
            if variant > 0 {
                child.routing_order = *random.pick(&ALL_ROUTING_ORDERS);
            }
            let how = if variant > 0 { format!("order {:?}", child.routing_order) } else { "seed".to_string() };
            child.operation = format!("reroute edges {} {how}", unique_edges.len());
            child.changed_edges = unique_edges.clone();
            child
        })
        .collect()
}

/// Rip-up and reroute: the defect's relations and relations running next to or crossing them.
fn reroute_near(
    graph: &DiagramGraph,
    genes: &Genes,
    edges: &[usize],
    parent: &EvaluationSummary,
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Genes> {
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
    reroute_edges(genes, &picked, random, limit.min(settings.max_reroute_candidates))
        .into_iter()
        .map(|mut child| {
            child.operation = format!("reroute near {count} {near_text}");
            // A fan tree with a relation routed anew tries every hub side again.
            child.fan_hub_sides.retain(|&fan, _| !graph.fans[fan].edges.iter().any(|edge| picked.contains(edge)));
            child
        })
        .collect()
}

/// Port change: forbid the exit or entry side the relation uses now. Only this relation is routed anew, the others
/// keep the parent's routes.
fn reroute_sides(
    graph: &DiagramGraph,
    genes: &Genes,
    edge: usize,
    parent: &EvaluationSummary,
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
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
    genes: &Genes,
    parent: &EvaluationSummary,
    edges: &[usize],
    nodes: &[usize],
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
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
    let ends = |route: &crate::router::Route| {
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
    genes: &Genes,
    parent: &EvaluationSummary,
    edges: &[usize],
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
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
pub fn swaps_of_crossing_sides(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, random: &mut Random, limit: usize) -> Vec<Genes> {
    let routes: Vec<&crate::router::Route> = parent.routes.iter().flatten().collect();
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
pub fn chain_level_children(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, limit: usize) -> Vec<Genes> {
    chain_level_at(graph, genes, parent, None, limit)
}

/// `chain_level_children` at one node, or at every node.
fn chain_level_at(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, at: Option<usize>, limit: usize) -> Vec<Genes> {
    let mut children = Vec::new();
    if graph.band_chains.is_empty() {
        return children;
    }
    let level = |key: (usize, usize, i32), route: &crate::router::Route, at_source: bool| {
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
pub fn chain_whole_children(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, limit: usize) -> Vec<Genes> {
    let mut children = Vec::new();
    if graph.band_chains.is_empty() {
        return children;
    }
    // The level of an end of a route: y on the left and the right, x on the top and the bottom.
    let level = |route: &crate::router::Route, at_source: bool| {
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
fn swap_children(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, pairs: &[SidePair], random: &mut Random, limit: usize) -> Vec<Genes> {
    random
        .shuffled(pairs)
        .into_iter()
        .take(limit)
        .map(|(first, second, ((node, side), ports, behind))| {
            let mut child = genes.child();
            let mut changed = Vec::new();
            let mut avoid = |child: &mut Genes, edge: usize, at_source: bool, offset: i32| {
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
    genes: &Genes,
    fan: usize,
    parent: &EvaluationSummary,
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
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
    let hub_sides: Vec<Genes> = match genes.fan_hub_sides.get(&fan) {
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
    let at_ends: Vec<Genes> = choices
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
fn reroute_free_side(graph: &DiagramGraph, genes: &Genes, parent: &EvaluationSummary, defect: &Defect) -> Option<Genes> {
    let (Some(side), Some(&hub)) = (defect.side, defect.nodes.first()) else {
        return None;
    };
    let at_hub = defect.kind == crate::score::DefectKind::Bundle(crate::bundles::BundleSign::Port);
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
    genes: &Genes,
    nodes: &[usize],
    random: &mut Random,
    settings: &SearchSettings,
    limit: usize,
) -> Vec<Genes> {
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
fn drop_rails(graph: &DiagramGraph, genes: &Genes, random: &mut Random) -> Option<Genes> {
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

/// Puts block targets into slots in fan order. Foreign nodes from the new slots move to the block's freed slots.
/// With `join` the fan is no longer split; with `repair` a child that broke the flow order is repaired.
fn place_fan_block(
    graph: &DiagramGraph,
    genes: &Genes,
    fan: usize,
    slots: &[(i32, i32)],
    operation: String,
    join: bool,
    repair: bool,
) -> Option<Genes> {
    let fan_data = &graph.fans[fan];
    let mut child = genes.child();
    if join {
        child.split_fans.retain(|&other| other != fan);
        child.loose_fans.retain(|&other| other != fan);
    }
    let fixed = |occupant: usize| {
        occupant == fan_data.common_node
            || block_of_node(graph, genes, occupant).is_some()
            || graph.rigid_of_node[occupant].is_some()
    };
    // A tall target takes the slots it covers along, right under its top slot.
    let mut unit = fan_data.members.clone();
    let mut unit_slots = slots.to_vec();
    for (&member, &(row, column)) in fan_data.members.iter().zip(slots) {
        for (below, slot) in graph.covered_slots(member).enumerate() {
            unit.push(slot);
            unit_slots.push((row + below as i32 + 1, column));
        }
    }
    let (child, displaced, repaired) = carry(graph, genes, child, &unit, &unit_slots, &fixed, repair)?;
    let moved: Vec<usize> = fan_data.members.iter().copied().chain(displaced).collect();
    let changed = rerouted(graph, &moved, repaired);
    Some(finish(child, changed, format!("{operation}{}", flow_text(repaired))))
}

/// The line a fan stands in now: a column or a row, its first slot, and whether members follow fan order along it.
struct FanLine {
    is_column: bool,
    first_row: i32,
    first_column: i32,
    ascending: bool,
}

fn fan_line(graph: &DiagramGraph, genes: &Genes, fan: usize) -> FanLine {
    let members = &graph.fans[fan].members;
    let is_column = members
        .iter()
        .all(|&member| genes.column[member] == genes.column[members[0]]);
    FanLine {
        is_column,
        first_row: members.iter().map(|&member| genes.row[member]).min().unwrap(),
        first_column: members.iter().map(|&member| genes.column[member]).min().unwrap(),
        ascending: if is_column {
            genes.row[members[1]] > genes.row[members[0]]
        } else {
            genes.column[members[1]] > genes.column[members[0]]
        },
    }
}

/// The top slots of a fan's members in a column or a row from a first slot, in fan order or reversed. In a column a
/// member starts right under the slots the member before it covers; in a row the tops stand on one row.
fn line_slots(graph: &DiagramGraph, fan: usize, row: i32, column: i32, is_column: bool, ascending: bool) -> Vec<(i32, i32)> {
    let members = &graph.fans[fan].members;
    let count = members.len();
    let mut tops = vec![(row, column); count];
    let mut along = 0;
    for step in 0..count {
        let index = if ascending { step } else { count - 1 - step };
        tops[index] = if is_column { (row + along, column) } else { (row, column + along) };
        along += if is_column { graph.span_of(members[index]) } else { 1 };
    }
    tops
}

/// A fan as a block beside its shared node: a column right or left of it, a row below or above it. A block keeps
/// its member order, other fans stand in fan order. A column is centred on the shared node by the slots its members
/// cover; a row above the shared node ends right over it.
fn beside_slots(graph: &DiagramGraph, genes: &Genes, fan: usize) -> Vec<(&'static str, Vec<(i32, i32)>)> {
    let fan_data = &graph.fans[fan];
    let count = fan_data.members.len() as i32;
    let height: i32 = fan_data.members.iter().map(|&member| graph.span_of(member)).sum();
    let tallest = fan_data.members.iter().map(|&member| graph.span_of(member)).max().unwrap_or(1);
    let ascending = !is_block(graph, genes, fan) || fan_line(graph, genes, fan).ascending;
    let (common_row, common_column) = (genes.row[fan_data.common_node], genes.column[fan_data.common_node]);
    let top = common_row - (height - 1) / 2;
    let left = common_column - (count - 1) / 2;
    vec![
        ("right", line_slots(graph, fan, top, common_column + 1, true, ascending)),
        ("left", line_slots(graph, fan, top, common_column - 1, true, ascending)),
        ("below", line_slots(graph, fan, common_row + 1, left, false, ascending)),
        ("above", line_slots(graph, fan, common_row - tallest, left, false, ascending)),
    ]
}

/// Which places the unified `place_fan` move offers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FanPlaces {
    /// A block beside the shared node: right, left, below, above.
    Beside,
    /// One column or row without making a block.
    Line,
    /// Every place: beside the shared node, the block's own slots in reverse order, one line.
    All,
    /// The places of a block in random order: beside the shared node, the block's own slots in reverse order.
    Block,
    /// No place: the members stay, and a split fan joins where they stand (`join_in_place`).
    Join,
}

/// Fan block — the unified move: members go as a block beside the shared node or into their own slots in reverse
/// order, and the fan is no longer split; or members line up in one column or row, the fan staying as it is.
/// Operation names: `place_fan right|left|below|above|reverse|line <fan>`, a line with ` col` or ` row` after the fan; the
/// second word is the place.
pub fn place_fan(
    graph: &DiagramGraph,
    genes: &Genes,
    fan: usize,
    places: FanPlaces,
    random: &mut Random,
    limit: usize,
) -> Vec<Genes> {
    let fan_id = &graph.fans[fan].id;
    if places == FanPlaces::Join {
        return join_in_place(graph, genes, fan).into_iter().collect();
    }
    let mut out = Vec::new();
    // A strict flow outranks a fan: the targets standing in a rigid group keep their slots. A tall target moves
    // with the block of its fan when tall targets may stand in a block, its covered slots along.
    let blockable = graph.fans[fan].blockable;
    let fixed_target = |member: usize| {
        graph.rigid_of_node[member].is_some_and(|group| group < graph.strict_groups || !blockable)
    };
    if graph.fans[fan].members.iter().any(|&member| fixed_target(member)) {
        return out;
    }
    let tall = graph.fans[fan].members.iter().any(|&member| graph.span_of(member) > 1);
    if places != FanPlaces::Line {
        let mut variants: Vec<(String, Vec<(i32, i32)>)> = beside_slots(graph, genes, fan)
            .into_iter()
            .map(|(place, slots)| (format!("place_fan {place} {fan_id}"), slots))
            .collect();
        if places != FanPlaces::Beside && is_block(graph, genes, fan) {
            variants.push(reversed_slots(graph, genes, fan));
        }
        if places != FanPlaces::All {
            variants = random.shuffled(&variants);
        }
        for (operation, slots) in variants {
            if out.len() >= limit {
                break;
            }
            out.extend(place_fan_block(graph, genes, fan, &slots, operation, true, false));
        }
    }
    // A line moves members one by one: a tall member would leave its covered slots behind.
    if matches!(places, FanPlaces::Line | FanPlaces::All) && out.len() < limit && !tall {
        out.extend(fan_into_line(graph, genes, fan, random, limit - out.len()));
    }
    out
}

/// Whether `place_fan join` has a child: the fan is split, or loose with its members standing as a block.
pub fn joins_in_place(graph: &DiagramGraph, genes: &Genes, fan: usize) -> bool {
    genes.is_fan_split(fan)
        || (genes.is_fan_loose(fan)
            && graph.fans[fan].blockable
            && crate::bundles::block_slots_valid(graph, &genes.row, &genes.column, fan))
}

/// `place_fan join <fan>`: the slots stay and the fan is joined where its members stand. A split fan whose members
/// stand as a block becomes one, any other split fan loose — routed as one tree, without the price of a split; a loose
/// fan whose members stand as a block becomes one. The fan's relations are routed anew; None — nothing to join.
fn join_in_place(graph: &DiagramGraph, genes: &Genes, fan: usize) -> Option<Genes> {
    if !joins_in_place(graph, genes, fan) {
        return None;
    }
    let mut child = genes.child();
    child.split_fans.retain(|&other| other != fan);
    child.loose_fans.retain(|&other| other != fan);
    let block = graph.fans[fan].blockable && crate::bundles::block_slots_valid(graph, &genes.row, &genes.column, fan);
    if !block {
        child.loose_fans.push(fan);
        child.loose_fans.sort_unstable();
    }
    child.fan_hub_sides.remove(&fan);
    if !placement_is_valid(graph, &child) {
        return None;
    }
    let operation = format!("place_fan join {}{}", graph.fans[fan].id, if block { " block" } else { " tree" });
    Some(finish(child, graph.fans[fan].edges.clone(), operation))
}

/// The block's own slots with the member order reversed.
fn reversed_slots(graph: &DiagramGraph, genes: &Genes, fan: usize) -> (String, Vec<(i32, i32)>) {
    let line = fan_line(graph, genes, fan);
    (
        format!("place_fan reverse {}", graph.fans[fan].id),
        line_slots(graph, fan, line.first_row, line.first_column, line.is_column, !line.ascending),
    )
}

/// Fan into one column or row: members off the common line move to the nearest free slots of the line.
fn fan_into_line(graph: &DiagramGraph, genes: &Genes, fan: usize, random: &mut Random, limit: usize) -> Vec<Genes> {
    let fan_data = &graph.fans[fan];
    let members = &fan_data.members;
    let member_set: HashSet<usize> = members.iter().copied().collect();
    let mut out = Vec::new();
    for axis in random.shuffled(&[Axis::Right, Axis::Down]) {
        let other_axis = axis.other();
        // The most frequent line of members; on a tie — a random one.
        let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
        for &member in members {
            *counts.entry(genes.along(axis)[member]).or_default() += 1;
        }
        let mut ranked: Vec<(i32, usize, f64)> = counts
            .into_iter()
            .map(|(line, count)| (line, count, random.next_fraction()))
            .collect();
        ranked.sort_by(|first, second| second.1.cmp(&first.1).then(first.2.total_cmp(&second.2)));
        let line = ranked[0].0;
        let mut child = genes.child();
        let on_line: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&member| genes.along(axis)[member] == line)
            .collect();
        let center = if on_line.is_empty() {
            genes.along(other_axis)[fan_data.common_node] as f64
        } else {
            on_line
                .iter()
                .map(|&member| genes.along(other_axis)[member] as f64)
                .sum::<f64>()
                / on_line.len() as f64
        };
        let mut moved = members.clone();
        let mut displaced = false;
        let mut all_placed = true;
        for &member in members {
            if child.along(axis)[member] == line {
                continue;
            }
            let mut placed = false;
            'search: for distance in 0..12 {
                for position in [
                    center.round() as i32 + distance,
                    center.round() as i32 - distance,
                ] {
                    if position < 0 {
                        continue;
                    }
                    let (row, column) = if axis == Axis::Right { (position, line) } else { (line, position) };
                    let occupant = child.node_at(row, column);
                    if occupant.is_some_and(|other| {
                        member_set.contains(&other)
                            || other == fan_data.common_node
                            || graph.rigid_of_node[other].is_some()
                    }) {
                        continue;
                    }
                    if let Some(other) = occupant {
                        child.row[other] = child.row[member];
                        child.column[other] = child.column[member];
                        moved.push(other);
                        displaced = true;
                    }
                    child.row[member] = row;
                    child.column[member] = column;
                    placed = true;
                    break 'search;
                }
            }
            if !placed {
                all_placed = false;
            }
        }
        if !all_placed || !placement_is_valid(graph, &child) {
            continue;
        }
        let axis_name = if axis == Axis::Right { "col" } else { "row" };
        out.push(finish(
            child,
            graph.edges_touching(&moved),
            format!("place_fan line {} {axis_name}{}", fan_data.id, if displaced { " ⇄" } else { "" }),
        ));
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// Nodes outside fan blocks and rigid groups one by one, whole fan blocks and whole rigid groups.
fn movable_units(graph: &DiagramGraph, genes: &Genes) -> Vec<(Vec<usize>, String)> {
    let blocks = block_fans(graph, genes);
    let in_block: HashSet<usize> = blocks
        .iter()
        .flat_map(|&fan| graph.fans[fan].members.iter().copied())
        .collect();
    let mut units: Vec<(Vec<usize>, String)> = (0..graph.nodes.len())
        .filter(|&node| !in_block.contains(&node) && graph.rigid_of_node[node].is_none())
        .map(|node| (vec![node], graph.nodes[node].id.clone()))
        .collect();
    units.extend(
        graph.rigid_groups.iter().map(|group| (group.nodes.clone(), format!("group {}", graph.nodes[group.nodes[0]].id))),
    );
    units.extend(blocks.iter().map(|&fan| {
        (
            graph.fans[fan].members.clone(),
            format!("fan {}", graph.fans[fan].id),
        )
    }));
    units
}

/// Which units a compaction moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactScope {
    /// No unit: empty rows and columns disappear. Takes no side.
    Empty,
    /// The units of the outermost line opposite the side: the line empties and disappears.
    Outer,
    /// Every unit, as far as free slots let it.
    All,
    /// One unit — a node or a whole fan block — given by one of its nodes.
    Unit(usize),
}

/// Sides a compaction moves towards, by index: the port side numbering.
pub const COMPACT_SIDES: [&str; 4] = ["right", "down", "left", "up"];

/// Scope names in operation names and in `try --op compact`.
pub const COMPACT_SCOPES: [&str; 4] = ["empty", "outer", "all", "unit"];

/// Removes empty rows and columns; the extra rails of removed corridors move with the remaining ones.
fn squeeze(graph: &DiagramGraph, genes: &Genes) -> Option<Genes> {
    let mut child = genes.child();
    squeeze_lines(&mut child);
    if child.row == genes.row && child.column == genes.column {
        return None;
    }
    placement_is_valid(graph, &child)
        .then(|| finish(child, (0..graph.edges.len()).collect(), "compact empty".to_string()))
}

/// Compaction: the units of the scope move one slot towards a side, the unit nearest to the side first. A unit is a
/// node outside fan blocks or a whole fan block. A slot taken by a node outside the scope is freed by a chain: that
/// node moves one slot further towards the side, up to `chain` nodes deep, a tall node as a whole; with `chain` 0
/// only free slots are taken.
/// The layout never grows: nothing moves beyond the outermost lines.
///
/// The scope decides the rest. `Outer`: every unit must leave its line, so a unit may also take the nearest slot
/// across, or a slot lines further when the next line has no place; the layout is checked once all have moved.
/// `All`: a unit repeats the step while slots are free; a step that makes the layout invalid is undone. `Unit`: one
/// step of one unit. `Empty`: no unit moves, empty lines disappear.
///
/// With `near`, relations passing next to the moved nodes are routed anew too. None if nothing moved or the result is
/// invalid.
fn compact(
    graph: &DiagramGraph,
    genes: &Genes,
    scope: CompactScope,
    side: Side,
    chain: usize,
    near: bool,
) -> Option<Genes> {
    if scope == CompactScope::Empty {
        return squeeze(graph, genes);
    }
    let horizontal = side_axis(side) == Axis::Right;
    let toward = side_step(side);
    let along_of = |genes: &Genes, node: usize| if horizontal { genes.column[node] } else { genes.row[node] };
    let across_of = |genes: &Genes, node: usize| if horizontal { genes.row[node] } else { genes.column[node] };
    let along = |slot: (i32, i32)| if horizontal { slot.1 } else { slot.0 };
    let slot_of = |along: i32, across: i32| if horizontal { (across, along) } else { (along, across) };
    let nodes = 0..graph.nodes.len();
    let (low, high) = (
        nodes.clone().map(|node| along_of(genes, node)).min()?,
        nodes.clone().map(|node| along_of(genes, node)).max()?,
    );
    if high == low {
        return None;
    }
    let (across_low, across_high) = (
        nodes.clone().map(|node| across_of(genes, node)).min()?,
        nodes.clone().map(|node| across_of(genes, node)).max()?,
    );
    // The outermost line opposite the side.
    let far = if toward == 1 { low } else { high };
    let mut units: Vec<(Vec<usize>, String)> = movable_units(graph, genes)
        .into_iter()
        .filter(|(unit, _)| match scope {
            CompactScope::Outer => unit.iter().any(|&node| along_of(genes, node) == far),
            CompactScope::Unit(node) => unit.contains(&node),
            _ => true,
        })
        .collect();
    // The unit nearest to the side moves first and makes room for the next.
    units.sort_by_key(|(unit, _)| unit.iter().map(|&node| (far - along_of(genes, node)).abs()).max().map(|depth| -depth));
    // A chain never pushes a node of the scope, nor a node of a group of strict flows: such a group moves only as a
    // unit of the scope. A tall node is pushed whole.
    let scope_nodes: Vec<usize> = units
        .iter()
        .flat_map(|(unit, _)| unit.iter().copied())
        .chain((0..graph.nodes.len()).filter(|&node| graph.rigid_of_node[node].is_some() && tall_group(graph, node).is_none()))
        .collect();
    let step = |slot: (i32, i32)| {
        let next = if horizontal { (slot.0, slot.1 + toward) } else { (slot.0 + toward, slot.1) };
        (along(next) >= low && along(next) <= high).then_some(next)
    };
    let reach = if scope == CompactScope::Outer { high - low } else { 1 };
    // A place for a unit: the chain moves that free it and the unit's new slots. Lines from the nearest; in a line
    // the nearest slots across win, then those moving the fewest nodes.
    let place = |child: &Genes, unit: &[usize], fixed: &[usize]| {
        let offsets: Vec<i32> = if scope == CompactScope::Outer {
            let (first, last) = (
                unit.iter().map(|&node| across_of(child, node)).min().expect("a unit has nodes"),
                unit.iter().map(|&node| across_of(child, node)).max().expect("a unit has nodes"),
            );
            (across_low - first..=across_high - last).collect()
        } else {
            vec![0]
        };
        for distance in 1..=reach {
            let mut best: Option<((i32, usize), Vec<(usize, (i32, i32))>, Vec<(i32, i32)>)> = None;
            for &offset in &offsets {
                let slots: Vec<(i32, i32)> = unit
                    .iter()
                    .map(|&node| slot_of(along_of(child, node) + toward * distance, across_of(child, node) + offset))
                    .collect();
                if slots.iter().any(|&slot| along(slot) < low || along(slot) > high) {
                    continue;
                }
                // The unit leaves its slots; the slots nearest to the side are freed first.
                let mut scratch = child.clone();
                for (index, &node) in unit.iter().enumerate() {
                    scratch.row[node] = -1000 - index as i32;
                    scratch.column[node] = -1000;
                }
                let mut order: Vec<usize> = (0..slots.len()).collect();
                order.sort_by_key(|&index| -toward * along(slots[index]));
                let mut held: Vec<usize> = fixed.to_vec();
                let mut moves: Vec<(usize, (i32, i32))> = Vec::new();
                let freed = order.into_iter().all(|index| {
                    let Some(chain_moves) = free_slot(graph, &scratch, slots[index], 0, chain, &step, &held) else {
                        return false;
                    };
                    for &(other, target) in &chain_moves {
                        scratch.row[other] = target.0;
                        scratch.column[other] = target.1;
                        held.push(other);
                    }
                    moves.extend(chain_moves);
                    true
                });
                if !freed {
                    continue;
                }
                let key = (offset.abs(), moves.len());
                if best.as_ref().is_none_or(|(best_key, _, _)| key < *best_key) {
                    best = Some((key, moves, slots));
                }
            }
            if let Some((_, moves, slots)) = best {
                return Some((moves, slots));
            }
        }
        None
    };
    let mut child = genes.child();
    let mut moved: Vec<usize> = Vec::new();
    let mut chained = false;
    for (unit, _) in &units {
        loop {
            let fixed: Vec<usize> = scope_nodes.iter().chain(&moved).copied().collect();
            let Some((moves, slots)) = place(&child, unit, &fixed) else {
                if scope == CompactScope::Outer {
                    return None;
                }
                break;
            };
            let before = (child.row.clone(), child.column.clone());
            for &(other, target) in &moves {
                child.row[other] = target.0;
                child.column[other] = target.1;
            }
            for (&node, &slot) in unit.iter().zip(&slots) {
                child.row[node] = slot.0;
                child.column[node] = slot.1;
            }
            if scope != CompactScope::Outer && !placement_is_valid(graph, &child) {
                (child.row, child.column) = before;
                break;
            }
            chained |= !moves.is_empty();
            moved.extend(moves.iter().map(|&(other, _)| other));
            moved.extend(unit.iter().copied());
            if scope != CompactScope::All {
                break;
            }
        }
    }
    if moved.is_empty() {
        return None;
    }
    moved.sort_unstable();
    moved.dedup();
    let (child, changed) = routed_after_move(graph, genes, child, &moved, near)?;
    let how = if chained { "chain" } else { "free" };
    let operation = match scope {
        CompactScope::Outer => format!("compact outer {} {how}", COMPACT_SIDES[side]),
        CompactScope::Unit(_) => format!("compact unit {} {} {how}", units[0].1, COMPACT_SIDES[side]),
        _ => format!("compact all {}", COMPACT_SIDES[side]),
    };
    Some(finish(child, changed, operation))
}

/// A child whose `moved` nodes took new slots, made ready to evaluate: the relations of the moved nodes are routed anew
/// and, with `near`, those passing next to an old or a new slot of them; the routing hints of those relations go; the
/// child normalised and accepted — a flow repaired routes every relation anew. With the relations it routes anew; None
/// when the placement is invalid and no repair makes it valid.
fn routed_after_move(graph: &DiagramGraph, genes: &Genes, mut child: Genes, moved: &[usize], near: bool) -> Option<(Genes, Vec<usize>)> {
    // Relations near the moved nodes are routed anew too: a route that went past an old or a new slot — the box of its
    // ends grown by a slot — may now block the moved nodes' routes or be needlessly long.
    let mut changed: Vec<usize> = graph.edges_touching(moved);
    if near {
        let touched: Vec<(i32, i32)> = moved
            .iter()
            .flat_map(|&node| [(genes.row[node], genes.column[node]), (child.row[node], child.column[node])])
            .collect();
        for (index, edge) in graph.edges.iter().enumerate() {
            let (rows, columns) = (
                (child.row[edge.source].min(child.row[edge.target]) - 1, child.row[edge.source].max(child.row[edge.target]) + 1),
                (child.column[edge.source].min(child.column[edge.target]) - 1, child.column[edge.source].max(child.column[edge.target]) + 1),
            );
            if !changed.contains(&index)
                && touched.iter().any(|&(row, column)| row >= rows.0 && row <= rows.1 && column >= columns.0 && column <= columns.1)
            {
                changed.push(index);
            }
        }
    }
    // Forbidden port sides and ports and hub sides of fans were chosen for the old slots: relations routed anew lose
    // them.
    child.avoided_sides.retain(|edge, _| !changed.contains(edge));
    child.avoided_ports.retain(|edge, _| !changed.contains(edge));
    child.routed_before.retain(|(first, then)| !changed.contains(first) && !changed.contains(then));
    child.fan_hub_sides.retain(|&fan, _| !graph.fans[fan].edges.iter().any(|edge| changed.contains(edge)));
    child.normalize();
    let (mut child, repaired) = accept(graph, child)?;
    if repaired {
        child.avoided_sides.clear();
        child.avoided_ports.clear();
        child.routed_before.clear();
        child.fan_hub_sides.clear();
    }
    let changed = if repaired { (0..graph.edges.len()).collect() } else { changed };
    Some((child, changed))
}

/// The obvious moves of compactness on a winner: the children of the pass after the search and after quick
/// (`search.final_compactions`), the moves of a node to a free slot near. Each moves nodes to free slots, keeps every other slot,
/// and routes anew the relations of the moved nodes and those passing next to them.
/// - A pull: every node of an outermost row or column of a region — the content of a container, or the picture — that is
///   sparse (one node there, or less than `compaction_sparse_share` of its slots taken), each to a free place off that
///   line inside its own container and no other, within `compaction_near_slots` of one of its neighbours, the fewest
///   slots away, then its relations the shortest; the node with the nearest place goes first. The line empties and the
///   region shrinks; when a node has no such place, or a flow names one as an item, there is no pull. A node on the main
///   path keeps the row or the column it shares with a main neighbour.
/// - A shut: a row or a column empty across a region between occupied ones, the region's nodes beyond it shifted one
///   slot toward it.
/// - A slide: a node one slot tall of at most `compaction_slide_links` relations, not a flow's item — or a run of such
///   nodes side by side across the move — moved together by up to `compaction_slide_slots` slots into free cells of
///   their own containers, every relation of a moved node as short or shorter and on its side, and the relations
///   shorter in all or an outer line of a region emptied.
/// - A fan move: a fan block on an outer line of its region one slot diagonally as a whole, its members in their order
///   or reversed, into free cells inside its own container and no other; outside containers it may step past the
///   picture's edge.
///
/// Children with the same slots are given once.
pub fn compaction_children(graph: &DiagramGraph, genes: &Genes, settings: &SearchSettings) -> Vec<Genes> {
    use crate::hashing::HashMap;
    let real = graph.real_nodes;
    let cells = |node: usize, row: i32, column: i32| (row..row + graph.span_of(node)).map(move |row| (row, column));
    let mut taken: HashMap<(i32, i32), usize> = HashMap::default();
    for node in 0..real {
        for cell in cells(node, genes.row[node], genes.column[node]) {
            taken.insert(cell, node);
        }
    }
    // The regions: the picture, then every container with its nodes, nested ones included.
    let mut regions: Vec<(Option<usize>, Vec<usize>)> = vec![(None, (0..real).collect())];
    regions.extend(
        graph.containers.iter().enumerate().map(|(frame, container)| (Some(frame), container.all_nodes.iter().copied().filter(|&node| node < real).collect())),
    );
    // The first and last row, the first and last column of the slots of some nodes.
    let rect = |members: &[usize]| {
        members.iter().flat_map(|&node| cells(node, genes.row[node], genes.column[node])).fold(
            (i32::MAX, i32::MIN, i32::MAX, i32::MIN),
            |(r0, r1, c0, c1), (row, column)| (r0.min(row), r1.max(row), c0.min(column), c1.max(column)),
        )
    };
    let neighbours = |node: usize| {
        let mut found: Vec<usize> = graph
            .edges_touching(&[node])
            .into_iter()
            .map(|edge| if graph.edges[edge].source == node { graph.edges[edge].target } else { graph.edges[edge].source })
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    };
    let flowed: HashSet<usize> = graph
        .flows
        .iter()
        .flat_map(|flow| &flow.items)
        .filter_map(|item| match item {
            crate::flows::FlowItem::Node(node) => Some(*node),
            crate::flows::FlowItem::Container(_) => None,
        })
        .collect();
    let mut out: Vec<Genes> = Vec::new();
    // A child with the nodes of `moves` in their new top slots, their covered slots under them.
    let mut add = |moves: &[(usize, (i32, i32))], operation: String, rails: Option<Axis>| {
        let mut child = genes.child();
        for &(node, (row, column)) in moves {
            for (below, slot) in std::iter::once(node).chain(graph.covered_slots(node)).enumerate() {
                child.row[slot] = row + below as i32;
                child.column[slot] = column;
            }
        }
        // A line of the picture shut: the extra rails of its corridors move with the lines that remain.
        if let Some(axis) = rails {
            *child.rails_mut(axis) = remap_extra_rails(genes.rails(axis), genes.along(axis), child.along(axis));
        }
        let moved: Vec<usize> = moves.iter().map(|&(node, _)| node).collect();
        if let Some((child, changed)) = routed_after_move(graph, genes, child, &moved, true)
            && !out.iter().any(|other: &Genes| other.row == child.row && other.column == child.column)
        {
            out.push(finish(child, changed, operation));
        }
    };
    let region_name = |frame: Option<usize>| frame.map_or("the picture".to_string(), |frame| graph.containers[frame].id.clone());
    // Pulls: every node of a sparse outer line of a region to a free place nearer in, so that the line empties. A place:
    // the slots away, the length of the relations in slots, the slot.
    type Place = (i32, f64, (i32, i32));
    for (frame, members) in &regions {
        if members.is_empty() {
            continue;
        }
        let (r0, r1, c0, c1) = rect(members);
        let lines: [(&str, Vec<(i32, i32)>); 4] = [
            ("top row", (c0..=c1).map(|c| (r0, c)).collect()),
            ("bottom row", (c0..=c1).map(|c| (r1, c)).collect()),
            ("left column", (r0..=r1).map(|r| (r, c0)).collect()),
            ("right column", (r0..=r1).map(|r| (r, c1)).collect()),
        ];
        for (side, line) in lines {
            let mut on_line: Vec<usize> = line.iter().filter_map(|cell| taken.get(cell).copied()).collect();
            let share = on_line.len() as f64 / line.len() as f64;
            on_line.sort_unstable();
            on_line.dedup();
            if line.len() < 2 || on_line.is_empty() || (on_line.len() > 1 && share >= settings.compaction_sparse_share) || on_line.iter().any(|node| flowed.contains(node)) {
                continue;
            }
            let line_cells: HashSet<(i32, i32)> = line.iter().copied().collect();
            let mut occupied = taken.clone();
            occupied.retain(|_, owner| !on_line.contains(owner));
            // The place of a node off the line: free, inside its own container and no other, near one of its
            // neighbours, in line with the main neighbours it is in line with now; the fewest slots away, then the
            // shortest relations.
            let place_of = |node: usize, occupied: &HashMap<(i32, i32), usize>| {
                let (row, column) = (genes.row[node], genes.column[node]);
                let (a0, a1, b0, b1) = graph.nodes[node].container.map_or((r0, r1, c0, c1), |own| rect(&regions[own + 1].1));
                let others: Vec<(i32, i32, i32, i32)> = regions[1..]
                    .iter()
                    .filter(|(_, nodes)| !nodes.is_empty() && !nodes.contains(&node))
                    .map(|(_, nodes)| rect(nodes))
                    .collect();
                let lined: Vec<(usize, bool)> = graph
                    .edges_touching(&[node])
                    .into_iter()
                    .filter(|&edge| graph.edges[edge].primary)
                    .map(|edge| if graph.edges[edge].source == node { graph.edges[edge].target } else { graph.edges[edge].source })
                    .filter(|&other| genes.row[other] == row || genes.column[other] == column)
                    .map(|other| (other, genes.row[other] == row))
                    .collect();
                let near = neighbours(node);
                let middle = |node: usize, row: i32| f64::from(row) + f64::from(graph.span_of(node) - 1) / 2.0;
                let length = |r: i32, c: i32| -> f64 {
                    near.iter().map(|&other| (middle(node, r) - middle(other, genes.row[other])).abs() + f64::from((c - genes.column[other]).abs())).sum()
                };
                let mut best: Option<Place> = None;
                for r in a0..=a1 {
                    for c in b0..=b1 {
                        let place: Vec<(i32, i32)> = cells(node, r, c).collect();
                        if place.iter().any(|cell| line_cells.contains(cell) || occupied.contains_key(cell) || cell.0 > a1)
                            || place.iter().any(|&(pr, pc)| others.iter().any(|&(e0, e1, f0, f1)| e0 <= pr && pr <= e1 && f0 <= pc && pc <= f1))
                            || lined.iter().any(|&(other, same_row)| if same_row { r != genes.row[other] } else { c != genes.column[other] })
                            || !near.iter().any(|&other| (r - genes.row[other]).abs().max((c - genes.column[other]).abs()) <= settings.compaction_near_slots)
                        {
                            continue;
                        }
                        let (away, relations) = ((r - row).abs() + (c - column).abs(), length(r, c));
                        if best.is_none_or(|(was_away, was_relations, _)| away < was_away || (away == was_away && relations < was_relations)) {
                            best = Some((away, relations, (r, c)));
                        }
                    }
                }
                best
            };
            // The nodes of the line one by one, the one with the nearest place first; a node with no place leaves the
            // line as it is.
            let mut moves: Vec<(usize, (i32, i32))> = Vec::new();
            let mut left = on_line.clone();
            while !left.is_empty() {
                let found: Vec<(usize, Option<Place>)> = left.iter().map(|&node| (node, place_of(node, &occupied))).collect();
                if found.iter().any(|(_, place)| place.is_none()) {
                    moves.clear();
                    break;
                }
                let (node, place) = found
                    .into_iter()
                    .map(|(node, place)| (node, place.expect("every node has a place")))
                    .min_by(|(_, first), (_, second)| (first.0, first.1).partial_cmp(&(second.0, second.1)).expect("lengths are numbers"))
                    .expect("a node is left");
                for cell in cells(node, place.2.0, place.2.1) {
                    occupied.insert(cell, node);
                }
                moves.push((node, place.2));
                left.retain(|&other| other != node);
            }
            if !moves.is_empty() {
                let names: Vec<String> = moves.iter().map(|&(node, (r, c))| format!("{} to {r},{c}", graph.nodes[node].id)).collect();
                add(&moves, format!("compact pull {side} of {}: {}", region_name(*frame), names.join(", ")), None);
            }
        }
    }
    // Shuts.
    for (frame, members) in &regions {
        if members.is_empty() {
            continue;
        }
        let (r0, r1, c0, c1) = rect(members);
        for (axis, low, high) in [(Axis::Down, r0, r1), (Axis::Right, c0, c1)] {
            let across_rows = axis == Axis::Down;
            for index in low + 1..high {
                let empty = if across_rows { (c0..=c1).all(|c| !taken.contains_key(&(index, c))) } else { (r0..=r1).all(|r| !taken.contains_key(&(r, index))) };
                if !empty {
                    continue;
                }
                let moves: Vec<(usize, (i32, i32))> = members
                    .iter()
                    .filter(|&&node| genes.along(axis)[node] > index)
                    .map(|&node| (node, if across_rows { (genes.row[node] - 1, genes.column[node]) } else { (genes.row[node], genes.column[node] - 1) }))
                    .collect();
                let line = if across_rows { "row" } else { "column" };
                add(&moves, format!("compact shut {line} {index} of {}", region_name(*frame)), frame.is_none().then_some(axis));
            }
        }
    }
    // Slides: a node one slot tall of few relations, or a run of such nodes side by side, moved together one or more
    // slots across into free cells of their own regions. Every relation of a moved node as short or shorter and on its
    // side; and a gain — the relations shorter in all, or an outer line of a region emptied.
    let region_of = |node: usize| graph.nodes[node].container.map_or(0, |own| own + 1);
    let slides = |moves: &[(usize, (i32, i32))]| -> bool {
        let at = |node: usize| moves.iter().find(|&&(moved, _)| moved == node).map_or((genes.row[node], genes.column[node]), |&(_, slot)| slot);
        let nodes: Vec<usize> = moves.iter().map(|&(node, _)| node).collect();
        // Rows measured at a node's middle: a tall node's relation runs from its middle row.
        let middle = |node: usize, row: i32| f64::from(row) + f64::from(graph.span_of(node) - 1) / 2.0;
        let (mut before, mut after) = (0.0, 0.0);
        for edge in graph.edges_touching(&nodes) {
            let (source, target) = (graph.edges[edge].source, graph.edges[edge].target);
            let old = (middle(target, genes.row[target]) - middle(source, genes.row[source]), f64::from(genes.column[target] - genes.column[source]));
            let new = (middle(target, at(target).0) - middle(source, at(source).0), f64::from(at(target).1 - at(source).1));
            let (old_length, new_length) = (old.0.abs() + old.1.abs(), new.0.abs() + new.1.abs());
            if new_length > old_length || [(old.0, new.0), (old.1, new.1)].iter().any(|&(old, new)| new != 0.0 && new.signum() != old.signum()) {
                return false;
            }
            (before, after) = (before + old_length, after + new_length);
        }
        // An outer line of a region emptied: no node of the region stays in the line a moved node left.
        let emptied = moves.iter().any(|&(node, (r, _))| {
            let members = &regions[region_of(node)].1;
            let (r0, r1, c0, c1) = rect(members);
            let (row, column) = (genes.row[node], genes.column[node]);
            let along_row = r == row;
            let outer = if along_row { column == c0 || column == c1 } else { row == r0 || row == r1 };
            outer && members.iter().all(|&other| nodes.contains(&other) || if along_row { genes.column[other] != column } else { genes.row[other] != row })
        });
        after < before || emptied
    };
    let room = |node: usize, (r, c): (i32, i32), moving: &[usize]| {
        let (a0, a1, b0, b1) = rect(&regions[region_of(node)].1);
        let foreign = regions[1..].iter().any(|(_, nodes)| !nodes.is_empty() && !nodes.contains(&node) && {
            let (e0, e1, f0, f1) = rect(nodes);
            e0 <= r && r <= e1 && f0 <= c && c <= f1
        });
        a0 <= r && r <= a1 && b0 <= c && c <= b1 && !foreign && taken.get(&(r, c)).is_none_or(|owner| moving.contains(owner))
    };
    let sliding: Vec<usize> = (0..real)
        .filter(|&node| graph.span_of(node) == 1 && !flowed.contains(&node) && graph.edges_touching(&[node]).len() <= settings.compaction_slide_links)
        .collect();
    for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        for size in 1..=settings.compaction_slide_slots {
            let target = |node: usize| (genes.row[node] + dr * size, genes.column[node] + dc * size);
            // Every cell on the way free; a node of the run may take the cell another leaves.
            let free = |node: usize, run: &[usize]| (1..=size).all(|step| room(node, (genes.row[node] + dr * step, genes.column[node] + dc * step), run));
            let able: Vec<usize> = sliding.iter().copied().filter(|&node| free(node, &[node])).collect();
            for &node in &able {
                let moves = [(node, target(node))];
                if slides(&moves) {
                    add(&moves, format!("compact slide {} to {},{}", graph.nodes[node].id, moves[0].1.0, moves[0].1.1), None);
                }
            }
            // Runs: nodes side by side across the direction of the move — in one row for a move up or down, in one
            // column for a move left or right —, each with room.
            let mut runs: Vec<Vec<usize>> = Vec::new();
            let mut ordered = able.clone();
            ordered.sort_by_key(|&node| if dr != 0 { (genes.row[node], genes.column[node]) } else { (genes.column[node], genes.row[node]) });
            for node in ordered {
                let next_to = runs.last().and_then(|run| run.last()).is_some_and(|&last| {
                    if dr != 0 { genes.row[last] == genes.row[node] && genes.column[last] + 1 == genes.column[node] } else { genes.column[last] == genes.column[node] && genes.row[last] + 1 == genes.row[node] }
                });
                if next_to {
                    runs.last_mut().expect("a run").push(node);
                } else {
                    runs.push(vec![node]);
                }
            }
            for run in runs.into_iter().filter(|run| run.len() > 1) {
                let moves: Vec<(usize, (i32, i32))> = run.iter().map(|&node| (node, target(node))).collect();
                if run.iter().all(|&node| free(node, &run)) && slides(&moves) {
                    let names: Vec<&str> = run.iter().map(|&node| graph.nodes[node].id.as_str()).collect();
                    add(&moves, format!("compact slide {} by {},{}", names.join("+"), dr * size, dc * size), None);
                }
            }
        }
    }
    // Fan moves: a fan block on an outer line of its region moved one slot diagonally as a whole — the two steps the
    // search's fan move takes one at a time, the first one dearer —, its members in their order or reversed. A block
    // outside containers may step past the picture's edge: a row more for a column fewer is the score's to judge.
    let fan_room = |node: usize, (r, c): (i32, i32), members: &[usize]| {
        let inside = graph.nodes[node].container.is_none_or(|own| {
            let (a0, a1, b0, b1) = rect(&regions[own + 1].1);
            a0 <= r && r <= a1 && b0 <= c && c <= b1
        });
        let foreign = regions[1..].iter().any(|(_, nodes)| !nodes.is_empty() && !nodes.contains(&node) && {
            let (e0, e1, f0, f1) = rect(nodes);
            e0 <= r && r <= e1 && f0 <= c && c <= f1
        });
        inside && !foreign && taken.get(&(r, c)).is_none_or(|owner| members.contains(owner))
    };
    for fan in block_fans(graph, genes) {
        let mut members = graph.fans[fan].members.clone();
        members.sort_by_key(|&node| (genes.row[node], genes.column[node]));
        let outer = members.iter().any(|&node| {
            let (r0, r1, c0, c1) = rect(&regions[region_of(node)].1);
            [r0, r1].contains(&genes.row[node]) || [c0, c1].contains(&genes.column[node])
        });
        if !outer || members.iter().any(|&node| graph.span_of(node) > 1 || flowed.contains(&node)) {
            continue;
        }
        for (dr, dc) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let slots: Vec<(i32, i32)> = members.iter().map(|&node| (genes.row[node] + dr, genes.column[node] + dc)).collect();
            for (order, reversed) in [(members.clone(), false), (members.iter().rev().copied().collect::<Vec<_>>(), true)] {
                let moves: Vec<(usize, (i32, i32))> = order.into_iter().zip(slots.iter().copied()).collect();
                if moves.iter().all(|&(node, slot)| fan_room(node, slot, &members)) {
                    let how = if reversed { " reversed" } else { "" };
                    add(&moves, format!("compact fan {} by {dr},{dc}{how}", graph.fans[fan].id), None);
                }
            }
        }
    }
    out
}

/// Variants of a compaction: with chains up to `chain` deep and with free slots only. The score decides.
pub fn compact_variants(
    graph: &DiagramGraph,
    genes: &Genes,
    scope: CompactScope,
    side: usize,
    chain: usize,
    near: bool,
) -> Vec<Genes> {
    let depths: &[usize] = if matches!(scope, CompactScope::Empty | CompactScope::All) { &[0] } else { &[chain, 0] };
    let mut variants: Vec<Genes> = Vec::new();
    for &depth in depths {
        if let Some(child) = compact(graph, genes, scope, side, depth, near)
            && !variants.iter().any(|other| other.row == child.row && other.column == child.column)
        {
            variants.push(child);
        }
    }
    variants
}

/// The leaders' probe: every unit left and up by a slot into free slots — an obvious improving shift does not depend
/// on chance.
pub fn compact_steps(graph: &DiagramGraph, genes: &Genes) -> Vec<Genes> {
    let mut out = Vec::new();
    for (unit, _) in movable_units(graph, genes) {
        for side in [2, 3] {
            out.extend(compact(graph, genes, CompactScope::Unit(unit[0]), side, 0, false));
        }
    }
    out
}

/// The compaction of a layout from every side, with no random choice: empty lines go, then all units move towards
/// each side. With `every` — for `try` — also each side's outermost line and every unit by a slot towards each side.
/// Children with the same slots are given once.
pub fn compact_all_sides(graph: &DiagramGraph, genes: &Genes, settings: &SearchSettings, every: bool) -> Vec<Genes> {
    let (chain, near) = (settings.compact_chain_depth, true);
    let mut out: Vec<Genes> = Vec::new();
    let mut add = |children: Vec<Genes>| {
        for child in children {
            if !out.iter().any(|other| other.row == child.row && other.column == child.column) {
                out.push(child);
            }
        }
    };
    add(compact_variants(graph, genes, CompactScope::Empty, 0, chain, near));
    for side in 0..4 {
        if every {
            add(compact_variants(graph, genes, CompactScope::Outer, side, chain, near));
        }
        add(compact_variants(graph, genes, CompactScope::All, side, chain, near));
    }
    if every {
        for (unit, _) in movable_units(graph, genes) {
            for side in 0..4 {
                add(compact_variants(graph, genes, CompactScope::Unit(unit[0]), side, chain, near));
            }
        }
    }
    out
}

/// Removes the empty rows and columns; the extra rails of removed corridors move with the remaining ones.
fn squeeze_lines(genes: &mut Genes) {
    for axis in [Axis::Right, Axis::Down] {
        let lines = squeeze_empty_lines(genes.along(axis));
        *genes.rails_mut(axis) = remap_extra_rails(genes.rails(axis), genes.along(axis), &lines);
        *genes.along_mut(axis) = lines;
    }
}

/// Extra rails after removing empty lines: the corridor of a new line takes the largest of the old ones.
pub fn remap_extra_rails(extra: &[i32], old_positions: &[i32], new_positions: &[i32]) -> Vec<i32> {
    let mut mapping: Vec<(i32, i32)> = old_positions
        .iter()
        .copied()
        .zip(new_positions.iter().copied())
        .collect();
    mapping.sort_unstable();
    mapping.dedup();
    let mut out: Vec<i32> = Vec::new();
    let value = |index: i32| extra.get(index as usize).copied().unwrap_or(0);
    for (old, new) in mapping {
        let needed = new as usize + 2;
        if out.len() < needed {
            out.resize(needed, 0);
        }
        out[new as usize] = out[new as usize].max(value(old));
        out[new as usize + 1] = out[new as usize + 1].max(value(old + 1));
    }
    out
}

/// The sides the packing variants compact toward.
const PACK_SIDES: [Side; 2] = [UP, LEFT];

/// One unit of a frame's content: a child frame with every node in it, or a node of the frame with its covered slots.
struct FrameUnit {
    nodes: Vec<usize>,
    name: String,
    is_frame: bool,
    /// Top row, left column, height and width in slots.
    top: i32,
    left: i32,
    height: i32,
    width: i32,
}

/// The units of a frame's content, in reading order: by column, then by row.
fn units(graph: &DiagramGraph, genes: &Genes, container: usize) -> Vec<FrameUnit> {
    let frame = &graph.containers[container];
    let mut out: Vec<FrameUnit> = Vec::new();
    let mut add = |nodes: Vec<usize>, name: String, is_frame: bool| {
        let rows = nodes.iter().map(|&node| genes.row[node]);
        let columns = nodes.iter().map(|&node| genes.column[node]);
        let (top, bottom) = (rows.clone().min().expect("a unit has nodes"), rows.max().expect("a unit has nodes"));
        let (left, right) = (columns.clone().min().expect("a unit has nodes"), columns.max().expect("a unit has nodes"));
        out.push(FrameUnit { nodes, name, is_frame, top, left, height: bottom - top + 1, width: right - left + 1 });
    };
    for &child in &frame.children {
        let nodes = graph.containers[child].all_nodes.clone();
        if !nodes.is_empty() {
            add(nodes, graph.containers[child].id.clone(), true);
        }
    }
    for &node in frame.direct_nodes.iter().filter(|&&node| node < graph.real_nodes) {
        let nodes: Vec<usize> = std::iter::once(node).chain(graph.covered_slots(node)).collect();
        add(nodes, graph.nodes[node].id.clone(), false);
    }
    out.sort_by_key(|unit| (unit.left, unit.top));
    out
}

/// A new shape of a frame's content: the offset of each unit, in the order of `units`, from the frame's top-left slot.
struct Shape {
    offsets: Vec<(i32, i32)>,
    operation: String,
}

/// Unit `moved` under (`below`) or beside its sibling `anchor`, aligned with its left or top side; the others stay.
fn beside(units: &[FrameUnit], moved: usize, anchor: usize, below: bool) -> Option<Shape> {
    let (a, m) = (&units[anchor], &units[moved]);
    let target = if below { (a.top + a.height, a.left) } else { (a.top, a.left + a.width) };
    if (m.top, m.left) == target {
        return None;
    }
    let mut places: Vec<(i32, i32)> = units.iter().map(|unit| (unit.top, unit.left)).collect();
    places[moved] = target;
    // The new place must not overlap another unit: what lies there moves along with it, past the moved unit.
    let overlaps = |one: usize, other: usize, places: &[(i32, i32)]| {
        let (first, second) = (&units[one], &units[other]);
        let (p, q) = (places[one], places[other]);
        p.0 < q.0 + second.height && q.0 < p.0 + first.height && p.1 < q.1 + second.width && q.1 < p.1 + first.width
    };
    for index in 0..units.len() {
        if index != moved && overlaps(index, moved, &places) {
            if below {
                places[index].0 = target.0 + m.height;
            } else {
                places[index].1 = target.1 + m.width;
            }
        }
    }
    for one in 0..units.len() {
        for other in one + 1..units.len() {
            if overlaps(one, other, &places) {
                return None;
            }
        }
    }
    let (top, left) = (places.iter().map(|p| p.0).min()?, places.iter().map(|p| p.1).min()?);
    let way = if below { "under" } else { "beside" };
    Some(Shape {
        offsets: places.iter().map(|&(row, column)| (row - top, column - left)).collect(),
        operation: format!("refold {way} {} {}", m.name, a.name),
    })
}

/// The units wrapped into `lines` columns (`by_columns`) or rows, in reading order: a column is filled from the top
/// and a row from the left up to an even share of the whole length, then the next one starts.
fn wrapped(units: &[FrameUnit], lines: i32, by_columns: bool) -> Option<Shape> {
    let length = |unit: &FrameUnit| if by_columns { unit.height } else { unit.width };
    let breadth = |unit: &FrameUnit| if by_columns { unit.width } else { unit.height };
    let mut order: Vec<usize> = (0..units.len()).collect();
    if !by_columns {
        order.sort_by_key(|&index| (units[index].top, units[index].left));
    }
    let total: i32 = units.iter().map(length).sum();
    let mut limit = units.iter().map(length).max()?.max((total + lines - 1) / lines);
    loop {
        // Lines of (along, across) offsets: the next unit goes on in the line while it fits the limit.
        let mut offsets = vec![(0, 0); units.len()];
        let (mut along, mut across, mut line_breadth, mut count) = (0, 0, 0, 1);
        for &index in &order {
            if along > 0 && along + length(&units[index]) > limit {
                across += line_breadth;
                (along, line_breadth, count) = (0, 0, count + 1);
            }
            offsets[index] = if by_columns { (along, across) } else { (across, along) };
            along += length(&units[index]);
            line_breadth = line_breadth.max(breadth(&units[index]));
        }
        if count <= lines {
            if count < lines {
                return None;
            }
            let way = if by_columns { "columns" } else { "rows" };
            return Some(Shape { offsets, operation: format!("refold wrap {lines} {way}") });
        }
        limit += 1;
    }
}

/// Every new shape of a frame's content: each child frame under and beside each sibling unit, and the units wrapped
/// into each other number of columns and of rows.
fn shapes(units: &[FrameUnit]) -> Vec<Shape> {
    let mut out = Vec::new();
    for moved in (0..units.len()).filter(|&index| units[index].is_frame) {
        for anchor in (0..units.len()).filter(|&index| index != moved) {
            out.extend(beside(units, moved, anchor, true));
            out.extend(beside(units, moved, anchor, false));
        }
    }
    let count = |starts: &mut Vec<i32>| {
        starts.sort_unstable();
        starts.dedup();
        starts.len() as i32
    };
    let (columns, rows) = (
        count(&mut units.iter().map(|unit| unit.left).collect()),
        count(&mut units.iter().map(|unit| unit.top).collect()),
    );
    for lines in 1..=units.len() as i32 {
        if lines != columns {
            out.extend(wrapped(units, lines, true));
        }
        if lines != rows {
            out.extend(wrapped(units, lines, false));
        }
    }
    out
}

/// Inserts `count` empty lines before line `at` of an axis: every slot of a node whose top (left) line is at or past
/// it moves on; a tall node moves with its covered slots. The extra rails of the corridors move with the lines.
fn insert_lines(graph: &DiagramGraph, genes: &mut Genes, at: i32, count: i32, axis: Axis, keep: &[usize]) {
    if count <= 0 {
        return;
    }
    for node in 0..graph.nodes.len() {
        if genes.along(axis)[graph.owner_of(node)] >= at && !keep.contains(&node) {
            genes.along_mut(axis)[node] += count;
        }
    }
    let rails = genes.rails_mut(axis);
    let index = (at.max(0) as usize).min(rails.len());
    for _ in 0..count {
        rails.insert(index, 0);
    }
}

/// The layout with a frame's content in a new shape: the shape's top-left slot is the frame's own, lines are inserted
/// past the frame where the shape is longer, and empty lines disappear. None when the result is not valid.
fn reshape(graph: &DiagramGraph, genes: &Genes, container: usize, units: &[FrameUnit], shape: &Shape) -> Option<Genes> {
    let rect = container_slot_rect(graph, container, &genes.row, &genes.column);
    let height = units.iter().zip(&shape.offsets).map(|(unit, offset)| offset.0 + unit.height).max()?;
    let width = units.iter().zip(&shape.offsets).map(|(unit, offset)| offset.1 + unit.width).max()?;
    let inside: Vec<usize> = units.iter().flat_map(|unit| unit.nodes.iter().copied()).collect();
    let mut child = genes.child();
    insert_lines(graph, &mut child, rect.last_row + 1, height - (rect.last_row - rect.first_row + 1), Axis::Down, &inside);
    insert_lines(graph, &mut child, rect.last_column + 1, width - (rect.last_column - rect.first_column + 1), Axis::Right, &inside);
    for (unit, offset) in units.iter().zip(&shape.offsets) {
        let (rows, columns) = (rect.first_row + offset.0 - unit.top, rect.first_column + offset.1 - unit.left);
        for &node in &unit.nodes {
            child.row[node] = genes.row[node] + rows;
            child.column[node] = genes.column[node] + columns;
        }
    }
    squeeze_lines(&mut child);
    child.normalize();
    let (child, _) = accept(graph, child)?;
    Some(child)
}

/// Every relation is routed anew: the slots around the frame moved. What the routing chose for the old slots goes.
fn routed_anew(graph: &DiagramGraph, mut child: Genes, operation: String) -> Genes {
    child.avoided_sides.clear();
    child.avoided_ports.clear();
    child.routed_before.clear();
    child.fan_hub_sides.clear();
    child.changed_edges = (0..graph.edges.len()).collect();
    child.operation = operation;
    child
}

/// The children of `refold` for one frame: every new shape of its content, each as it stands and packed toward the
/// top and toward the left. Children with the same slots are given once.
pub fn refold_frame(graph: &DiagramGraph, genes: &Genes, container: usize) -> Vec<Genes> {
    let units = units(graph, genes, container);
    if units.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<Genes> = Vec::new();
    let add = |child: Genes, out: &mut Vec<Genes>| {
        if !out.iter().any(|other| other.row == child.row && other.column == child.column) && (child.row != genes.row || child.column != genes.column) {
            out.push(child);
        }
    };
    let frame = &graph.containers[container].id;
    for shape in shapes(&units) {
        let Some(child) = reshape(graph, genes, container, &units, &shape) else {
            continue;
        };
        let operation = format!("{} in {frame}", shape.operation);
        for side in PACK_SIDES {
            if let Some(packed) = compact(graph, &child, CompactScope::All, side, 0, false) {
                add(routed_anew(graph, packed, format!("{operation} {}", COMPACT_SIDES[side])), &mut out);
            }
        }
        add(routed_anew(graph, child, operation), &mut out);
    }
    out
}

/// Every refold of every frame: the children of the pass after the search (`search.final_refold_cells`) and of
/// `genetic try --op refold` without a frame.
pub fn refolds_of_every_frame(graph: &DiagramGraph, genes: &Genes) -> Vec<Genes> {
    (0..graph.containers.len()).flat_map(|frame| refold_frame(graph, genes, frame)).collect()
}


/// Which unit of a defect `move_unit` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A random culprit node of the defect; without culprit nodes — any node.
    Culprit,
    /// A random culprit node; without culprit nodes — a random end of a random relation of the defect.
    End,
    /// The defect's fan block.
    Fan,
    /// A random container of the defect.
    Container,
    /// A random node of a random container of the defect.
    ContainerNode,
}

/// A move that fixes a defect, as picked by `mutations_for_defect`.
#[derive(Clone, Copy, Debug)]
pub enum Mutation {
    /// `move_unit`: the unit picked from the defect goes to the slots of the goals.
    MoveUnit(Pick, Goals),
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
    /// `place_fan` beside the shared node.
    PlaceFan,
    /// `place_fan line`: members into one column or row.
    PlaceFanLine,
    /// `place_fan` of the defect's fan block: beside the shared node or reversed.
    PlaceFanBlock,
    /// `place_fan` of a fan block one of the defect's culprits stands in: beside the shared node or reversed.
    PlaceFanOfEnd,
    /// `place_fan join`: the defect's split fan joined where its members stand.
    JoinFan,
    /// `compact`: empty lines go and all units move towards a side, from all four sides.
    Compact,
    /// `reroute orders`: the same slots, every relation routed anew in each of the other routing orders.
    RerouteOrders,
    /// The trunk of a fan tree of the defect's relations moved over, toward its shared node: the members' turn onto it
    /// stands 1 to `search.trunk_offset_max` rails from their side of the corridor, a child each.
    RerouteTrunk,
}

/// The trunk of every fan tree among the defect's relations moved over: for each fan routed as one tree — not a block,
/// not split —, a child for each offset from 1 to `search.trunk_offset_max` rails, the fan's relations routed anew.
fn trunk_children(graph: &DiagramGraph, genes: &Genes, defect: &Defect, settings: &SearchSettings) -> Vec<Genes> {
    let mut fans: Vec<usize> = defect.edges.iter().filter_map(|&edge| graph.edges[edge].fan).collect();
    fans.sort_unstable();
    fans.dedup();
    let mut out = Vec::new();
    for fan in fans.into_iter().filter(|&fan| !crate::bundles::is_block(graph, genes, fan) && !genes.is_fan_split(fan)) {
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

/// Fan blocks the culprits of a defect stand in: its nodes and the ends of its relations.
pub fn culprit_blocks(graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> Vec<usize> {
    let ends = defect.edges.iter().flat_map(|&edge| [graph.edges[edge].source, graph.edges[edge].target]);
    let mut blocks: Vec<usize> =
        defect.nodes.iter().copied().chain(ends).filter_map(|node| block_of_node(graph, genes, node)).collect();
    blocks.sort_unstable();
    blocks.dedup();
    blocks
}

/// Children for one defect: a random move among those of the defect's row, with equal chances. The search calls it
/// for its random move only: a defect is answered through `defects::move_chances`.
pub fn mutations_for_defect(
    graph: &DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    defect: &Defect,
    random: &mut Random,
    settings: &SearchSettings,
) -> Vec<Genes> {
    let moves = crate::defects::move_chances(graph, genes, defect, settings);
    // A row that leaves the search no move — with `search.gene_free_routing`, a row of routing moves alone — gives no
    // child.
    if moves.is_empty() {
        return Vec::new();
    }
    let mutation = random.pick(&moves).0;
    apply_mutation(graph, genes, parent, defect, mutation, random, settings)
}

/// Children of one move for a defect with every target it may take, not one drawn at random: a unit move of a culprit
/// or an end moves each culprit node in turn — each end of the defect's relations when it names no node. The other
/// moves, and a culprit move of a defect that names no node, are `apply_mutation`'s. The descent of the quick mode
/// takes its moves so: a step with no chance in it misses no target by a draw.
pub fn apply_mutation_every_target(
    graph: &DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    defect: &Defect,
    mutation: Mutation,
    random: &mut Random,
    settings: &SearchSettings,
) -> Vec<Genes> {
    let Mutation::MoveUnit(pick @ (Pick::Culprit | Pick::End), goals) = mutation else {
        return apply_mutation(graph, genes, parent, defect, mutation, random, settings);
    };
    let mut targets: Vec<usize> = Vec::new();
    if !defect.nodes.is_empty() {
        targets.extend(&defect.nodes);
    } else if pick == Pick::End {
        targets.extend(defect.edges.iter().flat_map(|&edge| [graph.edges[edge].source, graph.edges[edge].target]));
    } else {
        return apply_mutation(graph, genes, parent, defect, mutation, random, settings);
    }
    let mut seen = HashSet::default();
    targets.retain(|&node| seen.insert(node));
    targets
        .into_iter()
        .flat_map(|node| move_unit(graph, genes, Unit::Node(node), goals, random, settings.max_variants_per_operator))
        .collect()
}

/// Children of one move for a defect; the move's own target — a node, a relation, a container — is picked at random
/// among the defect's culprits.
pub fn apply_mutation(
    graph: &DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    defect: &Defect,
    mutation: Mutation,
    random: &mut Random,
    settings: &SearchSettings,
) -> Vec<Genes> {
    use Mutation::*;
    let limit = settings.max_variants_per_operator;
    let pick_node = |random: &mut Random| -> usize {
        if defect.nodes.is_empty() {
            random.below(graph.nodes.len())
        } else {
            *random.pick(&defect.nodes)
        }
    };
    let endpoint = |random: &mut Random| -> usize {
        if !defect.nodes.is_empty() {
            return *random.pick(&defect.nodes);
        }
        let edge = &graph.edges[*random.pick(&defect.edges)];
        if random.chance(0.5) {
            edge.source
        } else {
            edge.target
        }
    };
    match mutation {
        RerouteAddRails => reroute(graph, genes, parent, Reroute::AddRails(&defect.nodes), random, settings, limit),
        RerouteDropRails => reroute(graph, genes, parent, Reroute::DropRails, random, settings, limit),
        RerouteOrders => reroute(graph, genes, parent, Reroute::Orders, random, settings, limit),
        RerouteTrunk => trunk_children(graph, genes, defect, settings),
        MoveUnit(pick, goals) => {
            let unit = match pick {
                Pick::Culprit => Unit::Node(pick_node(random)),
                Pick::End => Unit::Node(endpoint(random)),
                Pick::Fan => Unit::Fan(defect.fan.expect("fan")),
                Pick::Container => Unit::Container(*random.pick(&defect.containers)),
                Pick::ContainerNode => {
                    let container = *random.pick(&defect.containers);
                    Unit::Node(*random.pick(&graph.containers[container].all_nodes))
                }
            };
            move_unit(graph, genes, unit, goals, random, limit)
        }
        RerouteNear => reroute(graph, genes, parent, Reroute::Near(&defect.edges), random, settings, limit),
        RerouteSides => reroute(graph, genes, parent, Reroute::Sides(defect.edges[0]), random, settings, limit),
        RerouteSidesAny => {
            let edge = *random.pick(&defect.edges);
            reroute(graph, genes, parent, Reroute::Sides(edge), random, settings, limit)
        }
        RerouteFanSide => {
            reroute(graph, genes, parent, Reroute::FanSide(defect.fan.expect("fan")), random, settings, limit)
        }
        RerouteFreeSide => reroute_free_side(graph, genes, parent, defect).into_iter().collect(),
        RerouteOtherPort => reroute_other_port(graph, genes, parent, &defect.edges, &defect.nodes, random, limit),
        RerouteChainPorts => chain_level_at(graph, genes, parent, defect.nodes.first().copied(), limit),
        PlaceFan => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Beside, random, limit),
        PlaceFanLine => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Line, random, limit),
        PlaceFanBlock => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Block, random, limit),
        JoinFan => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Join, random, limit),
        PlaceFanOfEnd => {
            let blocks = culprit_blocks(graph, genes, defect);
            if blocks.is_empty() {
                return Vec::new();
            }
            let fan = *random.pick(&blocks);
            place_fan(graph, genes, fan, FanPlaces::Block, random, limit)
        }
        Compact => compact_all_sides(graph, genes, settings, false),
    }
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
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![2, 0, 2, 4];
        genes.column = vec![3, 0, 0, 0];
        genes.split_fans.clear();
        genes.loose_fans.clear();
        let context = crate::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = crate::evaluation::evaluate(&context, &genes, None);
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

    #[test]
    fn remap_keeps_largest_corridor() {
        assert_eq!(
            remap_extra_rails(&[0, 3, 0, 5], &[0, 3], &[0, 1]),
            vec![0, 5, 0]
        );
    }

    /// A graph with tall nodes and a layout of it: the slots of the nodes of the spec, in spec order.
    fn tall_layout(spec: &str, spans: &[i32], slots: &[(i32, i32)]) -> (DiagramGraph, Genes) {
        let spec = crate::spec::tests::spec_from_json(spec);
        let graph = DiagramGraph::with_spans(&spec, spans).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        for (node, &slot) in slots.iter().enumerate() {
            (genes.row[node], genes.column[node]) = slot;
        }
        graph.restore_covered(&mut genes);
        assert!(placement_is_valid(&graph, &genes));
        (graph, genes)
    }

    fn slots_of(graph: &DiagramGraph, genes: &Genes) -> Vec<(i32, i32)> {
        (0..graph.real_nodes).map(|node| (genes.row[node], genes.column[node])).collect()
    }

    fn child_named<'a>(children: &'a [Genes], operation: &str) -> &'a Genes {
        children.iter().find(|child| child.operation == operation).unwrap_or_else(|| {
            panic!("no {operation} among {:?}", children.iter().map(|child| &child.operation).collect::<Vec<_>>())
        })
    }

    /// A tall node goes to the flow side of its neighbour; the nodes of the slots it takes go to the slots it left.
    #[test]
    fn tall_node_goes_to_a_target_slot() {
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"t","name":"T"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},
                         {"id":"d","name":"D"},{"id":"n","name":"N"}],
               "relations":[{"from":"t","to":"n"}]}"#,
            &[3],
            &[(0, 0), (0, 2), (1, 2), (2, 2), (0, 1), (1, 3)],
        );
        let children = move_unit(&graph, &genes, Unit::Node(0), Goals::Slots, &mut Random::new(1), 100);
        // The middle row of t on the row of n, in the column before it.
        let child = child_named(&children, "move_unit flow group t→0,2 ⇄ a,b,c");
        assert_eq!(slots_of(&graph, child), vec![(0, 2), (0, 0), (1, 0), (2, 0), (0, 1), (1, 3)]);
        // A covered slot names the same unit; every child is a valid placement with t whole.
        let by_covered = move_unit(&graph, &genes, Unit::Node(7), Goals::Slots, &mut Random::new(1), 100);
        assert_eq!(by_covered.len(), children.len());
        for child in &children {
            assert!(placement_is_valid(&graph, child), "{}", child.operation);
            assert!(crate::flows::rigid_groups_hold(&graph, child), "{}", child.operation);
        }
        // The best children stay, as for a node of one slot.
        assert_eq!(move_unit(&graph, &genes, Unit::Node(0), Goals::Slots, &mut Random::new(1), 2).len(), 2);
    }

    /// A tall node trades places with the stack beside it, with a tall node of its height and with the node under
    /// it; a node of one slot trades with a tall node beside it.
    #[test]
    fn tall_node_trades_with_a_stack() {
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"t","name":"T"},{"id":"w","name":"W"},{"id":"u","name":"U"},{"id":"a","name":"A"},
                         {"id":"v","name":"V"}],
               "relations":[{"from":"t","to":"v"}]}"#,
            &[3, 2, 2, 1, 3],
            &[(0, 0), (3, 0), (0, 1), (2, 1), (0, 2)],
        );
        let children = move_unit(&graph, &genes, Unit::Node(0), Goals::Trade, &mut Random::new(1), 100);
        // A tall node and a node of one slot, of three slots together.
        let child = child_named(&children, "move_unit trade group t→0,1 ⇄ u,a");
        assert_eq!(slots_of(&graph, child), vec![(0, 1), (3, 0), (0, 0), (2, 0), (0, 2)]);
        // A tall node of the same height.
        let child = child_named(&children, "move_unit trade group t→0,2 ⇄ v");
        assert_eq!(slots_of(&graph, child), vec![(0, 2), (3, 0), (0, 1), (2, 1), (0, 0)]);
        // The node under it: t steps down by the two slots of w, and w stands whole above it.
        let child = child_named(&children, "move_unit trade group t→2,0 ⇄ w");
        assert_eq!(slots_of(&graph, child), vec![(2, 0), (0, 0), (0, 1), (2, 1), (0, 2)]);
        for child in &children {
            assert!(placement_is_valid(&graph, child), "{}", child.operation);
        }
        // The node of one slot beside the bottom row of t: t comes into its column.
        let children = move_unit(&graph, &genes, Unit::Node(3), Goals::Trade, &mut Random::new(1), 100);
        let child = child_named(&children, "move_unit trade node a ⇄ t row");
        assert_eq!(slots_of(&graph, child), vec![(0, 1), (3, 0), (0, 0), (2, 0), (0, 2)]);
        // And right under u in one column: u steps over it.
        let child = child_named(&children, "move_unit trade node a ⇄ u column");
        assert_eq!(slots_of(&graph, child), vec![(0, 0), (3, 0), (1, 1), (0, 1), (0, 2)]);
    }

    /// A group of strict flows moves as before: a shift by a slot, never a target slot, never a trade, never pushed
    /// by a chain — also in a diagram with a tall node.
    #[test]
    fn strict_group_keeps_its_moves() {
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"d","name":"D"},{"id":"e","name":"E"},{"id":"x","name":"X"},{"id":"t","name":"T"},
                         {"id":"y","name":"Y"}],
               "flows":[{"id":"list","kind":"column","items":["d","e"]}],
               "relations":[{"from":"x","to":"d"},{"from":"d","to":"t"},{"from":"e","to":"y"}]}"#,
            &[1, 1, 1, 2],
            &[(0, 1), (1, 1), (0, 0), (0, 2), (1, 3)],
        );
        assert_eq!((graph.strict_groups, graph.rigid_groups.len()), (1, 2));
        for goals in [Goals::Slots, Goals::Trade, Goals::All] {
            let children = move_unit(&graph, &genes, Unit::Node(0), goals, &mut Random::new(1), 100);
            assert!(!children.is_empty());
            for child in &children {
                assert!(child.operation.starts_with("move_unit near group d "), "{}", child.operation);
                assert!(crate::flows::rigid_groups_hold(&graph, child));
            }
            // No node and no tall node takes a slot of the group.
            for unit in [2, 3, 4] {
                for child in move_unit(&graph, &genes, Unit::Node(unit), goals, &mut Random::new(1), 100) {
                    assert_eq!(
                        (child.row[1] - child.row[0], child.column[1] - child.column[0]),
                        (1, 0),
                        "{}",
                        child.operation
                    );
                    let operation = child.operation.split(" +flow").next().unwrap();
                    let displaced = operation.split(" ⇄ ").nth(1).unwrap_or("");
                    assert!(!displaced.split([',', ' ']).any(|id| id == "d" || id == "e"), "{}", child.operation);
                }
            }
        }
        // x pushed right meets the group: no chain moves it.
        assert!(compact(&graph, &genes, CompactScope::Unit(2), 0, 3, false).is_none());
    }

    /// A compaction chain pushes a tall node as a whole.
    #[test]
    fn chain_pushes_a_tall_node() {
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"y","name":"Y"},{"id":"a","name":"A"},{"id":"t","name":"T"},{"id":"z","name":"Z"}],
               "relations":[{"from":"a","to":"t"}]}"#,
            &[1, 1, 2],
            &[(0, 0), (1, 0), (0, 1), (3, 2)],
        );
        // a steps right into the lower slot of t; t steps right whole.
        let child = compact(&graph, &genes, CompactScope::Unit(1), 0, 1, false).unwrap();
        assert_eq!(child.operation, "compact unit a right chain");
        assert_eq!(slots_of(&graph, &child), vec![(0, 0), (1, 1), (0, 2), (3, 2)]);
        assert!(placement_is_valid(&graph, &child));
        // Without a chain the slot is not free.
        assert!(compact(&graph, &genes, CompactScope::Unit(1), 0, 0, false).is_none());
        // z stands under t pushed down by y: the chain takes z along, two nodes deep.
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"y","name":"Y"},{"id":"t","name":"T"},{"id":"z","name":"Z"},{"id":"q","name":"Q"},
                         {"id":"p","name":"P"}]}"#,
            &[1, 2],
            &[(0, 0), (1, 0), (3, 0), (0, 1), (4, 1)],
        );
        assert!(compact(&graph, &genes, CompactScope::Unit(0), 1, 1, false).is_none());
        let child = compact(&graph, &genes, CompactScope::Unit(0), 1, 2, false).unwrap();
        assert_eq!(slots_of(&graph, &child), vec![(1, 0), (2, 0), (4, 0), (0, 1), (4, 1)]);
    }
}
