//! Defect-driven mutations. Each move returns 0..K children — valid ones only.
//! A child is a copy of the genes with a change and a list of changed relations: their routes are routed anew.

use crate::evaluation::EvaluationSummary;
use crate::fans::{block_fans, block_of_node, is_block};
use crate::genes::{ALL_ROUTING_ORDERS, AvoidedSides, Genes};
use crate::graph::{DiagramGraph, FanDirection};
use crate::placement::{accept, placement_is_valid, squeeze_empty_lines};
use crate::random::Random;
use crate::score::{Defect, fan_facing_side};
use crate::settings::SearchSettings;
use crate::sizes::container_cell_rect;
use std::collections::{BTreeMap, HashSet};

/// Cell axis: rows or columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Axis {
    Row,
    Column,
}

fn axis_values(genes: &Genes, axis: Axis) -> &Vec<i32> {
    match axis {
        Axis::Row => &genes.row,
        Axis::Column => &genes.column,
    }
}

fn finish(
    mut child: Genes,
    graph: &DiagramGraph,
    changed_edges: Vec<usize>,
    operation: String,
) -> Genes {
    child.changed_edges = changed_edges;
    child.operation = operation;
    let _ = graph;
    child
}

/// Rough estimate of a node position: relation length in cells, reverse direction, alignment with a neighbour's row.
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
        let weight = if edge.primary { 2.0 } else { 1.0 };
        cost += weight * (row_delta + column_delta.abs());
        if column_delta < 0.0 {
            cost += weight * 3.0;
        }
        if row_delta != 0.0 && column_delta != 0.0 {
            cost += weight * 1.5;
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
    /// A rigid group: the nodes of strict flows in the cells the spec fixes, or a tall node with the cells it covers.
    Group(usize),
}

/// Where `move_unit` may put a node or a tall node. A fan block, a container and a group of strict flows shift by a
/// cell — the goal `near` — whatever is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goals {
    /// `near` — a neighbouring cell; `line` — the row or column of a linked neighbour; `flow` — the cell before a
    /// target or after a source; `centre` — the neighbours' barycentre.
    Cells,
    /// `trade` — the cell of a node of the same container in the same row or column; for a tall node — the cells
    /// beside, above or under it that hold as many cells as it covers.
    Trade,
    /// Every goal.
    All,
}

/// Puts the nodes of a unit into new cells; a foreign node standing in a new cell goes to the old cell of the unit's
/// node that took its place; if that cell is taken by the unit too — to the old cell of the node that took it, and so
/// on down to a cell the unit freed. Returns the displaced nodes; None if one of them is `fixed`.
fn relocate(
    genes: &Genes,
    child: &mut Genes,
    unit: &[usize],
    cells: &[(i32, i32)],
    fixed: &dyn Fn(usize) -> bool,
) -> Option<Vec<usize>> {
    let old_cells: Vec<(i32, i32)> = unit.iter().map(|&node| (genes.row[node], genes.column[node])).collect();
    let mut displaced = Vec::new();
    for (index, &cell) in cells.iter().enumerate() {
        if old_cells.contains(&cell) {
            continue;
        }
        let Some(occupant) = genes.node_at(cell.0, cell.1) else {
            continue;
        };
        if fixed(occupant) {
            return None;
        }
        let (mut row, mut column) = old_cells[index];
        let mut steps = 0;
        while let Some(next) = cells.iter().position(|&taken| taken == (row, column)) {
            (row, column) = old_cells[next];
            steps += 1;
            if steps > cells.len() {
                return None;
            }
        }
        child.row[occupant] = row;
        child.column[occupant] = column;
        displaced.push(occupant);
    }
    for (&node, &cell) in unit.iter().zip(cells) {
        child.row[node] = cell.0;
        child.column[node] = cell.1;
    }
    Some(displaced)
}

/// A unit carried into new cells — the common step of `move_unit` and `place_fan`: displaced
/// nodes go to the cells the unit freed, the layout is normalized and checked. With `repair` a child that broke the
/// flow order is repaired. Returns the child, the displaced nodes and whether a repair happened.
fn carry(
    graph: &DiagramGraph,
    genes: &Genes,
    mut child: Genes,
    unit: &[usize],
    cells: &[(i32, i32)],
    fixed: &dyn Fn(usize) -> bool,
    repair: bool,
) -> Option<(Genes, Vec<usize>, bool)> {
    let displaced = relocate(genes, &mut child, unit, cells, fixed)?;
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

/// A tall node — the rigid group of a node with the cells it covers — carried to a new top cell. The cells it takes
/// and the cells it leaves are paired from the top, so the nodes of the taken cells keep their order in the freed
/// ones: nodes of one cell, and a tall node that stands in the taken cells whole. A fan block and a group of strict
/// flows are never displaced. Returns the child, the displaced nodes and whether a flow repair happened.
fn carry_tall(graph: &DiagramGraph, genes: &Genes, group: usize, top: (i32, i32)) -> Option<(Genes, Vec<usize>, bool)> {
    let members = &graph.rigid_groups[group].nodes;
    let old_cells: Vec<(i32, i32)> = members.iter().map(|&node| (genes.row[node], genes.column[node])).collect();
    let cells: Vec<(i32, i32)> = (0..members.len() as i32).map(|below| (top.0 + below, top.1)).collect();
    let taken = cells.iter().filter(|cell| !old_cells.contains(cell));
    let freed = old_cells.iter().filter(|cell| !cells.contains(cell));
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
    for (&node, &cell) in members.iter().zip(&cells) {
        (child.row[node], child.column[node]) = cell;
    }
    child.normalize();
    let (child, repaired) = accept(graph, child)?;
    Some((child, displaced, repaired))
}

/// The tall node a node stands in as its top or as a covered cell: the rigid group of that tall node. None for a
/// node of one cell and for a node of a strict flow.
fn tall_group(graph: &DiagramGraph, node: usize) -> Option<usize> {
    graph.rigid_of_node[node].filter(|&group| group >= graph.strict_groups)
}

/// The top cell a tall node takes to trade places with a node of one cell: beside it, the node's column in the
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

/// Top cells a tall node may go to, with the goal that proposed each: the goals of `node_targets` read by the rows
/// the node covers. `line` — a covered row, the middle one first, on the row of a neighbour's side ports, the
/// neighbour's column, and the cells right under and over the neighbour; `flow` — the same rows in the column before
/// a target or after a source; `trade` — the same rows of every other column, a step over the node above or under
/// it, and the cells of a tall node of the same height.
fn tall_targets(graph: &DiagramGraph, genes: &Genes, node: usize, goals: Goals) -> Vec<((i32, i32), &'static str)> {
    let (start_row, start_column) = (genes.row[node], genes.column[node]);
    let span = graph.span_of(node);
    let middle = (span - 1) / 2;
    let port_row = |other: usize| genes.row[other] + (graph.span_of(other) - 1) / 2;
    let offsets: Vec<i32> = std::iter::once(middle).chain((0..span).filter(|&offset| offset != middle)).collect();
    let mut targets: Vec<((i32, i32), &'static str)> = Vec::new();
    let mut add_target = |row: i32, column: i32, goal: &'static str| {
        if (row, column) != (start_row, start_column) && !targets.iter().any(|&(cell, _)| cell == (row, column)) {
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
    if goals != Goals::Cells {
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

/// Cells a node may go to, with the goal that proposed each: the first goal to name a cell keeps it.
fn node_targets(graph: &DiagramGraph, genes: &Genes, node: usize, goals: Goals) -> Vec<((i32, i32), &'static str)> {
    let (start_row, start_column) = (genes.row[node], genes.column[node]);
    let mut targets: Vec<((i32, i32), &'static str)> = Vec::new();
    let mut add_target = |row: i32, column: i32, goal: &'static str| {
        if (row, column) != (start_row, start_column) && !targets.iter().any(|&(cell, _)| cell == (row, column)) {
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
    if goals != Goals::Cells {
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

/// A child of `move_unit` for one target cell: the genes, the moved nodes, whether a flow repair happened, and the
/// operation name.
type Carried = (Genes, Vec<usize>, bool, String);

/// The children of a node or a tall node for its target cells. They are ranked by a rough estimate of the moved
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
    for (cell, goal) in targets {
        let Some((child, moved, repaired, operation)) = build(cell, goal) else {
            continue;
        };
        let gain = if ranked {
            let cost = |genes: &Genes| moved.iter().map(|&moved_node| local_cost(graph, genes, moved_node)).sum::<f64>();
            cost(genes) - cost(&child) + random.next_fraction() * 0.5
        } else {
            0.0
        };
        let changed = rerouted(graph, &moved, repaired);
        scored.push((finish(child, graph, changed, operation), gain));
        if !ranked && scored.len() >= limit {
            break;
        }
    }
    if ranked {
        scored.sort_by(|first, second| second.1.total_cmp(&first.1));
    }
    scored.into_iter().take(limit).map(|(child, _)| child).collect()
}

/// Unit move — the unified move: a unit goes to target cells, and the nodes of the taken cells go to the cells the
/// unit freed. A unit is a node outside fan blocks, a whole fan block or a whole container.
///
/// A node has the goals of `Goals`; its children are ranked by a rough estimate of the moved nodes' relations —
/// length in cells, reverse direction, alignment — and the best `limit` stay. `Goals::Trade` alone tries random
/// partners instead. A tall node — a node with the cells it covers — has the same goals, read by its rows
/// (`tall_targets`), and the same ranking; a node of one cell aimed at a cell of a tall node trades places with it.
/// A fan block, a container and a group of strict flows shift by a cell to a random side; the places of a block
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
    // A node of a rigid group moves only with its group; a node of a fan block — with its block.
    let unit = match unit {
        Unit::Node(node) => match graph.rigid_of_node[node] {
            Some(group) => Unit::Group(group),
            None => block_of_node(graph, genes, node).map_or(unit, Unit::Fan),
        },
        other => other,
    };
    match unit {
        Unit::Node(node) => {
            let in_block =
                |other: usize| block_of_node(graph, genes, other).is_some() || graph.rigid_of_node[other].is_some();
            let tall_nodes = graph.rigid_groups.len() > graph.strict_groups;
            let targets = node_targets(graph, genes, node, goals);
            let id = &graph.nodes[node].id;
            ranked_children(graph, genes, targets, goals, random, limit, &|cell, goal| {
                // A cell of a tall node: the two trade places, the tall node moving as a whole.
                let tall = if tall_nodes { genes.node_at(cell.0, cell.1).map(|other| graph.owner_of(other)) } else { None };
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
                let (child, displaced, repaired) = carry(graph, genes, genes.child(), &[node], &[cell], &in_block, true)?;
                let operation = if goal == "trade" {
                    let other = displaced[0];
                    let line = if genes.column[other] == genes.column[node] { "column" } else { "row" };
                    format!("move_unit trade node {id} ⇄ {} {line}{}", graph.nodes[other].id, flow_text(repaired))
                } else {
                    format!(
                        "move_unit {goal} node {id}→{},{}{}{}",
                        cell.0,
                        cell.1,
                        displaced_text(graph, &displaced),
                        flow_text(repaired)
                    )
                };
                let moved = std::iter::once(node).chain(displaced.iter().copied()).collect();
                Some((child, moved, repaired, operation))
            })
        }
        // A tall node goes where a node of one cell can: its top cell to the cells of `tall_targets`.
        Unit::Group(group) if group >= graph.strict_groups => {
            let members = &graph.rigid_groups[group].nodes;
            let id = &graph.nodes[members[0]].id;
            let targets = tall_targets(graph, genes, members[0], goals);
            ranked_children(graph, genes, targets, goals, random, limit, &|cell, goal| {
                let (child, displaced, repaired) = carry_tall(graph, genes, group, cell)?;
                let operation = format!(
                    "move_unit {goal} group {id}→{},{}{}{}",
                    cell.0,
                    cell.1,
                    displaced_text(graph, &displaced),
                    flow_text(repaired)
                );
                let moved = members.iter().copied().chain(displaced).collect();
                Some((child, moved, repaired, operation))
            })
        }
        Unit::Fan(fan) => {
            let fan_id = &graph.fans[fan].id;
            let count = graph.fans[fan].members.len() as i32;
            let line = fan_line(graph, genes, fan);
            // A shift keeps the split of a fan.
            let variants: Vec<(String, Vec<(i32, i32)>)> =
                [("down", 1, 0), ("up", -1, 0), ("right", 0, 1), ("left", 0, -1)]
                    .into_iter()
                    .map(|(side, row, column)| {
                        (
                            format!("move_unit near fan {fan_id} {side}"),
                            line_cells(count, line.first_row + row, line.first_column + column, line.is_column, line.ascending),
                        )
                    })
                    .collect();
            let mut out = Vec::new();
            for (operation, cells) in random.shuffled(&variants) {
                out.extend(place_fan_block(graph, genes, fan, &cells, operation, false, true));
                if out.len() >= limit {
                    break;
                }
            }
            out
        }
        Unit::Container(container) => {
            let members = &graph.containers[container].all_nodes;
            let mut out = Vec::new();
            for (dr, dc) in random.shuffled(&[(1, 0), (-1, 0), (0, 1), (0, -1)]) {
                let cells: Vec<(i32, i32)> =
                    members.iter().map(|&member| (genes.row[member] + dr, genes.column[member] + dc)).collect();
                let Some((child, displaced, repaired)) =
                    carry(graph, genes, genes.child(), members, &cells, &|other| graph.rigid_of_node[other].is_some(), true)
                else {
                    continue;
                };
                let operation = format!(
                    "move_unit near container {} {dr},{dc}{}{}",
                    graph.containers[container].id,
                    displaced_text(graph, &displaced),
                    flow_text(repaired)
                );
                let moved: Vec<usize> = members.iter().copied().chain(displaced).collect();
                out.push(finish(child, graph, rerouted(graph, &moved, repaired), operation));
                if out.len() >= limit {
                    break;
                }
            }
            out
        }
        Unit::Group(group) => {
            // A group of strict flows shifts by a cell; the nodes of the cells it takes go to the cells it freed.
            let members = &graph.rigid_groups[group].nodes;
            let fixed =
                |other: usize| block_of_node(graph, genes, other).is_some() || graph.rigid_of_node[other].is_some();
            let mut out = Vec::new();
            for (dr, dc) in random.shuffled(&[(1, 0), (-1, 0), (0, 1), (0, -1)]) {
                let cells: Vec<(i32, i32)> =
                    members.iter().map(|&member| (genes.row[member] + dr, genes.column[member] + dc)).collect();
                let Some((child, displaced, repaired)) =
                    carry(graph, genes, genes.child(), members, &cells, &fixed, true)
                else {
                    continue;
                };
                let operation = format!(
                    "move_unit near group {} {dr},{dc}{}{}",
                    graph.nodes[members[0]].id,
                    displaced_text(graph, &displaced),
                    flow_text(repaired)
                );
                let moved: Vec<usize> = members.iter().copied().chain(displaced).collect();
                out.push(finish(child, graph, rerouted(graph, &moved, repaired), operation));
                if out.len() >= limit {
                    break;
                }
            }
            out
        }
    }
}

/// Frees a cell: a free one costs nothing; an occupied one moves its node one line further by `step`, recursively, up
/// to `limit` nodes deep. A tall node is pushed whole, each cell it steps into freed the same way. Nodes of `fixed`
/// do not move. Returns the moves (node, cell), the deepest first, or None.
fn free_cell(
    graph: &DiagramGraph,
    child: &Genes,
    cell: (i32, i32),
    depth: usize,
    limit: usize,
    step: &dyn Fn((i32, i32)) -> Option<(i32, i32)>,
    fixed: &[usize],
) -> Option<Vec<(usize, (i32, i32))>> {
    let Some(occupant) = child.node_at(cell.0, cell.1) else {
        return Some(Vec::new());
    };
    if depth >= limit || fixed.contains(&occupant) {
        return None;
    }
    if let Some(group) = tall_group(graph, occupant) {
        let members = &graph.rigid_groups[group].nodes;
        let cell_of = |node: usize| (child.row[node], child.column[node]);
        let mut moves = Vec::new();
        for &member in members {
            let next = step(cell_of(member))?;
            // A cell of the node itself is freed by its own step.
            if !members.iter().any(|&other| cell_of(other) == next) {
                moves.extend(free_cell(graph, child, next, depth + 1, limit, step, fixed)?);
            }
        }
        for &member in members {
            moves.push((member, step(cell_of(member))?));
        }
        return Some(moves);
    }
    let next = step(cell)?;
    let mut moves = free_cell(graph, child, next, depth + 1, limit, step, fixed)?;
    moves.push((occupant, next));
    Some(moves)
}

/// A move that changed node cells leaves the parent's forbidden port sides on the relations it routes anew: they were
/// chosen for the old cells. Those the move did not set itself are dropped.
pub fn drop_stale_avoided(parent: &Genes, child: &mut Genes) {
    if parent.row == child.row && parent.column == child.column {
        return;
    }
    let changed = child.changed_edges.clone();
    child
        .avoided_sides
        .retain(|edge, sides| !changed.contains(edge) || parent.avoided_sides.get(edge) != Some(sides));
}

/// Swap two whole containers of one parent: each lands its top-left corner in the other's place.
/// Where a block lacks room, empty rows and columns are inserted across the diagram; compaction removes extras.
pub fn swap_containers(
    graph: &DiagramGraph,
    genes: &Genes,
    first: usize,
    second: usize,
) -> Option<Genes> {
    let (a, b) = (
        container_cell_rect(graph, first, &genes.row, &genes.column),
        container_cell_rect(graph, second, &genes.row, &genes.column),
    );
    let size = |rect: &crate::sizes::CellRect| {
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
        graph,
        (0..graph.edges.len()).collect(),
        operation,
    ))
}

/// Pairs of containers of one parent: what `swap_containers` may swap.
pub fn sibling_containers(graph: &DiagramGraph) -> Vec<(usize, usize)> {
    (0..graph.containers.len())
        .flat_map(|first| (first + 1..graph.containers.len()).map(move |second| (first, second)))
        .filter(|&(first, second)| graph.containers[first].parent == graph.containers[second].parent)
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
        graph,
        (0..graph.edges.len()).collect(),
        operation,
    ))
}

/// What the unified `reroute` move is restricted by. The cells stay; relations are routed anew under the restriction.
pub enum Reroute<'a> {
    /// These relations alone, with another seed and order: the baseline of `try`.
    Edges(&'a [usize]),
    /// These relations and relations running next to or crossing them.
    Near(&'a [usize]),
    /// A relation with its exit side, its entry side or both forbidden.
    Sides(usize),
    /// The branches of a fan with every side forbidden but one.
    FanSide(usize),
    /// More rails in a corridor next to these nodes.
    AddRails(&'a [usize]),
    /// Fewer added rails in a corridor that has them.
    DropRails,
    /// Every relation anew in each of the other routing orders.
    Orders,
}

/// Reroute — the unified move: the same cells, relations routed anew under a restriction.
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
        Reroute::Near(edges) => reroute_near(genes, edges, parent, random, settings, limit),
        Reroute::Sides(edge) => reroute_sides(graph, genes, edge, parent, random, limit),
        Reroute::FanSide(fan) => reroute_fan_side(graph, genes, fan, parent, random, limit),
        Reroute::AddRails(nodes) => add_rails(graph, genes, nodes, random, settings, limit),
        Reroute::DropRails => drop_rails(graph, genes, random).into_iter().collect(),
        Reroute::Orders => reroute_orders(graph, genes),
    }
}

/// The same cells with every relation routed anew in each of the other routing orders: a relation routed earlier may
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
        let cells: HashSet<usize> = route.crossings.iter().copied().collect();
        for other in parent.routes.iter().flatten() {
            if picked.contains(&other.edge) {
                continue;
            }
            let close = other.crossings.iter().any(|&crossing| {
                cells.contains(&crossing)
                    || cells.contains(&(crossing + 1))
                    || (crossing > 0 && cells.contains(&(crossing - 1)))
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
            finish(child, graph, vec![edge], operation)
        })
        .collect()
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
    let mut counts = [0usize; 4];
    for &edge in &fan_data.edges {
        if let Some(route) = &parent.routes[edge] {
            counts[if at_targets {
                route.target_side
            } else {
                route.source_side
            }] += 1;
        }
    }
    let mut by_count: Vec<usize> = (0..4).filter(|&side| counts[side] > 0).collect();
    by_count.sort_by_key(|&side| std::cmp::Reverse(counts[side]));
    // Sides with the reason they are offered: facing the shared node, used by branches now, any other.
    let mut choices: Vec<(usize, &str)> = fan_facing_side(graph, fan_data, &genes.row, &genes.column)
        .into_iter()
        .map(|side| (side, "facing"))
        .collect();
    let used: Vec<(usize, &str)> = by_count.into_iter().map(|side| (side, "used")).collect();
    let others: Vec<(usize, &str)> = random.shuffled(&[0, 1, 2, 3]).into_iter().map(|side| (side, "other")).collect();
    for (side, reason) in used.into_iter().chain(others) {
        if !choices.iter().any(|&(chosen, _)| chosen == side) {
            choices.push((side, reason));
        }
    }
    let end = if at_targets { "targets" } else { "sources" };
    choices
        .into_iter()
        .take(limit)
        .map(|(side, reason)| {
            let mut child = genes.child();
            for &edge in &fan_data.edges {
                let avoided = child.avoided_sides.entry(edge).or_default();
                let others: Vec<usize> = (0..4).filter(|&other| other != side).collect();
                if at_targets {
                    avoided.incoming = others;
                } else {
                    avoided.outgoing = others;
                }
            }
            finish(
                child,
                graph,
                fan_data.edges.clone(),
                format!("reroute fan-side {} {side} {reason} at {end}", fan_data.id),
            )
        })
        .collect()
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
        corridors.push((Axis::Column, genes.column[node]));
        corridors.push((Axis::Column, genes.column[node] + 1));
        corridors.push((Axis::Row, genes.row[node]));
        corridors.push((Axis::Row, genes.row[node] + 1));
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (axis, index) in random.shuffled(&corridors) {
        if !seen.insert((axis, index)) {
            continue;
        }
        let mut child = genes.child();
        let rails = if axis == Axis::Column {
            &mut child.extra_column_rails
        } else {
            &mut child.extra_row_rails
        };
        while rails.len() <= index as usize {
            rails.push(0);
        }
        if rails[index as usize] >= settings.max_extra_rails {
            continue;
        }
        rails[index as usize] +=
            random.between(settings.inserted_rails[0], settings.inserted_rails[1]);
        let axis_name = if axis == Axis::Column { "X" } else { "Y" };
        out.push(finish(
            child,
            graph,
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
    let extras: Vec<(Axis, usize)> = genes
        .extra_column_rails
        .iter()
        .enumerate()
        .filter(|(_, rails)| **rails > 0)
        .map(|(index, _)| (Axis::Column, index))
        .chain(
            genes
                .extra_row_rails
                .iter()
                .enumerate()
                .filter(|(_, rails)| **rails > 0)
                .map(|(index, _)| (Axis::Row, index)),
        )
        .collect();
    if extras.is_empty() {
        return None;
    }
    let (axis, index) = *random.pick(&extras);
    let mut child = genes.child();
    let rails = if axis == Axis::Column {
        &mut child.extra_column_rails
    } else {
        &mut child.extra_row_rails
    };
    rails[index] = (rails[index] - random.between(1, 3)).max(0);
    let axis_name = if axis == Axis::Column { "X" } else { "Y" };
    Some(finish(
        child,
        graph,
        (0..graph.edges.len()).collect(),
        format!("reroute rails- {axis_name}{index}"),
    ))
}

/// Puts block targets into cells in fan order. Foreign nodes from the new cells move to the block's freed cells.
/// With `join` the fan is no longer split; with `repair` a child that broke the flow order is repaired.
fn place_fan_block(
    graph: &DiagramGraph,
    genes: &Genes,
    fan: usize,
    cells: &[(i32, i32)],
    operation: String,
    join: bool,
    repair: bool,
) -> Option<Genes> {
    let fan_data = &graph.fans[fan];
    let mut child = genes.child();
    if join {
        child.split_fans.retain(|&other| other != fan);
    }
    let fixed = |occupant: usize| {
        occupant == fan_data.common_node
            || block_of_node(graph, genes, occupant).is_some()
            || graph.rigid_of_node[occupant].is_some()
    };
    let (child, displaced, repaired) = carry(graph, genes, child, &fan_data.members, cells, &fixed, repair)?;
    let moved: Vec<usize> = fan_data.members.iter().copied().chain(displaced).collect();
    let changed = rerouted(graph, &moved, repaired);
    Some(finish(child, graph, changed, format!("{operation}{}", flow_text(repaired))))
}

/// The line a fan stands in now: a column or a row, its first cell, and whether members follow fan order along it.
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

/// Cells of `count` members in a column or a row from a first cell, in fan order or reversed.
fn line_cells(count: i32, row: i32, column: i32, is_column: bool, ascending: bool) -> Vec<(i32, i32)> {
    (0..count)
        .map(|index| {
            let offset = if ascending { index } else { count - 1 - index };
            if is_column { (row + offset, column) } else { (row, column + offset) }
        })
        .collect()
}

/// A fan as a block beside its shared node: a column right or left of it, a row below or above it. A block keeps
/// its member order, other fans stand in fan order.
fn beside_cells(graph: &DiagramGraph, genes: &Genes, fan: usize) -> Vec<(&'static str, Vec<(i32, i32)>)> {
    let fan_data = &graph.fans[fan];
    let count = fan_data.members.len() as i32;
    let ascending = !is_block(graph, genes, fan) || fan_line(graph, genes, fan).ascending;
    let (common_row, common_column) = (genes.row[fan_data.common_node], genes.column[fan_data.common_node]);
    let top = common_row - (count - 1) / 2;
    let left = common_column - (count - 1) / 2;
    vec![
        ("right", line_cells(count, top, common_column + 1, true, ascending)),
        ("left", line_cells(count, top, common_column - 1, true, ascending)),
        ("below", line_cells(count, common_row + 1, left, false, ascending)),
        ("above", line_cells(count, common_row - 1, left, false, ascending)),
    ]
}

/// Which places the unified `place_fan` move offers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FanPlaces {
    /// A block beside the shared node: right, left, below, above.
    Beside,
    /// One column or row without making a block.
    Line,
    /// Every place: beside the shared node, the block's own cells in reverse order, one line.
    All,
    /// The places of a block in random order: beside the shared node, the block's own cells in reverse order.
    Block,
}

/// Fan block — the unified move: members go as a block beside the shared node or into their own cells in reverse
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
    let mut out = Vec::new();
    // A strict flow outranks a fan: the targets standing in a rigid group keep their cells.
    if graph.fans[fan].members.iter().any(|&member| graph.rigid_of_node[member].is_some()) {
        return out;
    }
    if places != FanPlaces::Line {
        let mut variants: Vec<(String, Vec<(i32, i32)>)> = beside_cells(graph, genes, fan)
            .into_iter()
            .map(|(place, cells)| (format!("place_fan {place} {fan_id}"), cells))
            .collect();
        if places != FanPlaces::Beside && is_block(graph, genes, fan) {
            variants.push(reversed_cells(graph, genes, fan));
        }
        if places != FanPlaces::All {
            variants = random.shuffled(&variants);
        }
        for (operation, cells) in variants {
            if out.len() >= limit {
                break;
            }
            out.extend(place_fan_block(graph, genes, fan, &cells, operation, true, false));
        }
    }
    if matches!(places, FanPlaces::Line | FanPlaces::All) && out.len() < limit {
        out.extend(fan_into_line(graph, genes, fan, random, limit - out.len()));
    }
    out
}

/// The block's own cells with the member order reversed.
fn reversed_cells(graph: &DiagramGraph, genes: &Genes, fan: usize) -> (String, Vec<(i32, i32)>) {
    let line = fan_line(graph, genes, fan);
    let count = graph.fans[fan].members.len() as i32;
    (
        format!("place_fan reverse {}", graph.fans[fan].id),
        line_cells(count, line.first_row, line.first_column, line.is_column, !line.ascending),
    )
}

/// Fan into one column or row: members off the common line move to the nearest free cells of the line.
fn fan_into_line(graph: &DiagramGraph, genes: &Genes, fan: usize, random: &mut Random, limit: usize) -> Vec<Genes> {
    let fan_data = &graph.fans[fan];
    let members = &fan_data.members;
    let member_set: HashSet<usize> = members.iter().copied().collect();
    let mut out = Vec::new();
    for axis in random.shuffled(&[Axis::Column, Axis::Row]) {
        let other_axis = if axis == Axis::Column {
            Axis::Row
        } else {
            Axis::Column
        };
        // The most frequent line of members; on a tie — a random one.
        let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
        for &member in members {
            *counts.entry(axis_values(genes, axis)[member]).or_default() += 1;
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
            .filter(|&member| axis_values(genes, axis)[member] == line)
            .collect();
        let center = if on_line.is_empty() {
            axis_values(genes, other_axis)[fan_data.common_node] as f64
        } else {
            on_line
                .iter()
                .map(|&member| axis_values(genes, other_axis)[member] as f64)
                .sum::<f64>()
                / on_line.len() as f64
        };
        let mut moved = members.clone();
        let mut displaced = false;
        let mut all_placed = true;
        for &member in members {
            if axis_values(&child, axis)[member] == line {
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
                    let (row, column) = if axis == Axis::Column {
                        (position, line)
                    } else {
                        (line, position)
                    };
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
        let axis_name = if axis == Axis::Column { "col" } else { "row" };
        out.push(finish(
            child,
            graph,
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
    /// Every unit, as far as free cells let it.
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
    let row = squeeze_empty_lines(&genes.row);
    let column = squeeze_empty_lines(&genes.column);
    if row == genes.row && column == genes.column {
        return None;
    }
    let mut child = genes.child();
    child.extra_column_rails = remap_extra_rails(&genes.extra_column_rails, &genes.column, &column);
    child.extra_row_rails = remap_extra_rails(&genes.extra_row_rails, &genes.row, &row);
    child.row = row;
    child.column = column;
    placement_is_valid(graph, &child)
        .then(|| finish(child, graph, (0..graph.edges.len()).collect(), "compact empty".to_string()))
}

/// Compaction: the units of the scope move one cell towards a side, the unit nearest to the side first. A unit is a
/// node outside fan blocks or a whole fan block. A cell taken by a node outside the scope is freed by a chain: that
/// node moves one cell further towards the side, up to `chain` nodes deep, a tall node as a whole; with `chain` 0
/// only free cells are taken.
/// The layout never grows: nothing moves beyond the outermost lines.
///
/// The scope decides the rest. `Outer`: every unit must leave its line, so a unit may also take the nearest cell
/// across, or a cell lines further when the next line has no place; the layout is checked once all have moved.
/// `All`: a unit repeats the step while cells are free; a step that makes the layout invalid is undone. `Unit`: one
/// step of one unit. `Empty`: no unit moves, empty lines disappear.
///
/// With `near`, relations passing next to the moved nodes are routed anew too. Side: 0 — right, 1 — down, 2 — left,
/// 3 — up. None if nothing moved or the result is invalid.
pub fn compact(
    graph: &DiagramGraph,
    genes: &Genes,
    scope: CompactScope,
    side: usize,
    chain: usize,
    near: bool,
) -> Option<Genes> {
    if scope == CompactScope::Empty {
        return squeeze(graph, genes);
    }
    let horizontal = side == 0 || side == 2;
    let toward = if side < 2 { 1 } else { -1 };
    let along_of = |genes: &Genes, node: usize| if horizontal { genes.column[node] } else { genes.row[node] };
    let across_of = |genes: &Genes, node: usize| if horizontal { genes.row[node] } else { genes.column[node] };
    let along = |cell: (i32, i32)| if horizontal { cell.1 } else { cell.0 };
    let cell_of = |along: i32, across: i32| if horizontal { (across, along) } else { (along, across) };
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
    let step = |cell: (i32, i32)| {
        let next = if horizontal { (cell.0, cell.1 + toward) } else { (cell.0 + toward, cell.1) };
        (along(next) >= low && along(next) <= high).then_some(next)
    };
    let reach = if scope == CompactScope::Outer { high - low } else { 1 };
    // A place for a unit: the chain moves that free it and the unit's new cells. Lines from the nearest; in a line
    // the nearest cells across win, then those moving the fewest nodes.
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
                let cells: Vec<(i32, i32)> = unit
                    .iter()
                    .map(|&node| cell_of(along_of(child, node) + toward * distance, across_of(child, node) + offset))
                    .collect();
                if cells.iter().any(|&cell| along(cell) < low || along(cell) > high) {
                    continue;
                }
                // The unit leaves its cells; the cells nearest to the side are freed first.
                let mut scratch = child.clone();
                for (index, &node) in unit.iter().enumerate() {
                    scratch.row[node] = -1000 - index as i32;
                    scratch.column[node] = -1000;
                }
                let mut order: Vec<usize> = (0..cells.len()).collect();
                order.sort_by_key(|&index| -toward * along(cells[index]));
                let mut held: Vec<usize> = fixed.to_vec();
                let mut moves: Vec<(usize, (i32, i32))> = Vec::new();
                let freed = order.into_iter().all(|index| {
                    let Some(chain_moves) = free_cell(graph, &scratch, cells[index], 0, chain, &step, &held) else {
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
                    best = Some((key, moves, cells));
                }
            }
            if let Some((_, moves, cells)) = best {
                return Some((moves, cells));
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
            let Some((moves, cells)) = place(&child, unit, &fixed) else {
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
            for (&node, &cell) in unit.iter().zip(&cells) {
                child.row[node] = cell.0;
                child.column[node] = cell.1;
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
    // Relations near the moved nodes are routed anew too: a route that went past an old or a new cell — the box of its
    // ends grown by a cell — may now block the moved nodes' routes or be needlessly long.
    let mut changed: Vec<usize> = graph.edges_touching(&moved);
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
    // Forbidden port sides were chosen for the old cells: relations routed anew lose them.
    child.avoided_sides.retain(|edge, _| !changed.contains(edge));
    child.normalize();
    let (mut child, repaired) = accept(graph, child)?;
    if repaired {
        child.avoided_sides.clear();
    }
    let changed = if repaired { (0..graph.edges.len()).collect() } else { changed };
    let how = if chained { "chain" } else { "free" };
    let operation = match scope {
        CompactScope::Outer => format!("compact outer {} {how}", COMPACT_SIDES[side]),
        CompactScope::Unit(_) => format!("compact unit {} {} {how}", units[0].1, COMPACT_SIDES[side]),
        _ => format!("compact all {}", COMPACT_SIDES[side]),
    };
    Some(finish(child, graph, changed, operation))
}

/// Variants of a compaction: with chains up to `chain` deep and with free cells only. The score decides.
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

/// The leaders' probe: every unit left and up by a cell into free cells — an obvious improving shift does not depend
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
/// each side. With `every` — for `try` — also each side's outermost line and every unit by a cell towards each side.
/// Children with the same cells are given once.
pub fn compact_all_sides(graph: &DiagramGraph, genes: &Genes, settings: &SearchSettings, every: bool) -> Vec<Genes> {
    let (chain, near) = (settings.compact_chain_depth, settings.compact_reroute_near);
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

/// Sides towards which an outermost line of the layout is worth pushing for a defect with containers: the line holds a
/// node of the container and an empty cell of its frame. Side numbering as in `compact`: the units move towards it.
pub fn sparse_outer_sides(graph: &DiagramGraph, genes: &Genes, defect: &Defect) -> Vec<usize> {
    let nodes = 0..graph.nodes.len();
    let Some(bounds) = (|| {
        Some([
            nodes.clone().map(|node| genes.column[node]).min()?,
            nodes.clone().map(|node| genes.row[node]).min()?,
            nodes.clone().map(|node| genes.column[node]).max()?,
            nodes.clone().map(|node| genes.row[node]).max()?,
        ])
    })() else {
        return Vec::new();
    };
    let mut sides = Vec::new();
    for &container in &defect.containers {
        let members = &graph.containers[container].all_nodes;
        // Index = the side the units move towards: 0 — right (the left line), 1 — down, 2 — left, 3 — up.
        for side in 0..4 {
            let horizontal = side == 0 || side == 2;
            let along = |node: usize| if horizontal { genes.column[node] } else { genes.row[node] };
            let across = |node: usize| if horizontal { genes.row[node] } else { genes.column[node] };
            let on_line = members.iter().filter(|&&node| along(node) == bounds[side]).count() as i32;
            let (Some(low), Some(high)) = (members.iter().map(|&node| across(node)).min(), members.iter().map(|&node| across(node)).max())
            else {
                continue;
            };
            if on_line > 0 && on_line < high - low + 1 && !sides.contains(&side) {
                sides.push(side);
            }
        }
    }
    sides
}

/// `compact outer` for a defect: the lines `sparse_outer_sides` names go inward, with a chain and by free cells. Each
/// variant is given as `compact` leaves it and with every relation routed anew in each routing order: the routing
/// order kept from the wider layout may lose a label or cross lines on the narrower one. The score decides.
fn compact_outer_for_defect(graph: &DiagramGraph, genes: &Genes, defect: &Defect, settings: &SearchSettings) -> Vec<Genes> {
    let (chain, near) = (settings.compact_chain_depth, settings.compact_reroute_near);
    let mut out: Vec<Genes> = Vec::new();
    for side in sparse_outer_sides(graph, genes, defect) {
        for child in compact_variants(graph, genes, CompactScope::Outer, side, chain, near) {
            if out.iter().any(|other| other.row == child.row && other.column == child.column) {
                continue;
            }
            for order in crate::genes::ALL_ROUTING_ORDERS {
                if order == child.routing_order {
                    continue;
                }
                let mut anew = child.clone();
                anew.routing_order = order;
                anew.avoided_sides.clear();
                anew.changed_edges = (0..graph.edges.len()).collect();
                anew.operation = format!("{} order {order:?}", child.operation);
                out.push(anew);
            }
            out.push(child);
        }
    }
    out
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
    /// `move_unit`: the unit picked from the defect goes to the cells of the goals.
    MoveUnit(Pick, Goals),
    /// `reroute near`: the defect's relations and those next to them.
    RerouteNear,
    /// `reroute sides` of the defect's first relation.
    RerouteSides,
    /// `reroute sides` of a random relation of the defect.
    RerouteSidesAny,
    /// `reroute fan-side`: one side for the branches of the defect's fan.
    RerouteFanSide,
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
    /// `compact`: empty lines go and all units move towards a side, from all four sides.
    Compact,
    /// `compact outer`: the outermost line on which a frame of the defect has a node and an empty cell goes inward.
    /// Only with `search.unified.compact_outer`.
    CompactOuter,
    /// `reroute orders`: the same cells, every relation routed anew in each of the other routing orders.
    /// Only with `search.unified.reroute_orders`.
    RerouteOrders,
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
    let mutation = random.pick(&moves).0;
    apply_mutation(graph, genes, parent, defect, mutation, random, settings)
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
        PlaceFan => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Beside, random, limit),
        PlaceFanLine => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Line, random, limit),
        PlaceFanBlock => place_fan(graph, genes, defect.fan.expect("fan"), FanPlaces::Block, random, limit),
        PlaceFanOfEnd => {
            let blocks = culprit_blocks(graph, genes, defect);
            if blocks.is_empty() {
                return Vec::new();
            }
            let fan = *random.pick(&blocks);
            place_fan(graph, genes, fan, FanPlaces::Block, random, limit)
        }
        Compact => compact_all_sides(graph, genes, settings, false),
        CompactOuter => compact_outer_for_defect(graph, genes, defect, settings),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remap_keeps_largest_corridor() {
        assert_eq!(
            remap_extra_rails(&[0, 3, 0, 5], &[0, 3], &[0, 1]),
            vec![0, 5, 0]
        );
    }

    /// A graph with tall nodes and a layout of it: the cells of the nodes of the spec, in spec order.
    fn tall_layout(spec: &str, spans: &[i32], cells: &[(i32, i32)]) -> (DiagramGraph, Genes) {
        let spec = crate::spec::tests::spec_from_json(spec);
        let graph = DiagramGraph::with_spans(&spec, spans).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        for (node, &cell) in cells.iter().enumerate() {
            (genes.row[node], genes.column[node]) = cell;
        }
        graph.restore_covered(&mut genes);
        assert!(placement_is_valid(&graph, &genes));
        (graph, genes)
    }

    fn cells_of(graph: &DiagramGraph, genes: &Genes) -> Vec<(i32, i32)> {
        (0..graph.real_nodes).map(|node| (genes.row[node], genes.column[node])).collect()
    }

    fn child_named<'a>(children: &'a [Genes], operation: &str) -> &'a Genes {
        children.iter().find(|child| child.operation == operation).unwrap_or_else(|| {
            panic!("no {operation} among {:?}", children.iter().map(|child| &child.operation).collect::<Vec<_>>())
        })
    }

    /// A tall node goes to the flow side of its neighbour; the nodes of the cells it takes go to the cells it left.
    #[test]
    fn tall_node_goes_to_a_target_cell() {
        let (graph, genes) = tall_layout(
            r#"{"nodes":[{"id":"t","name":"T"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},
                         {"id":"d","name":"D"},{"id":"n","name":"N"}],
               "relations":[{"from":"t","to":"n"}]}"#,
            &[3],
            &[(0, 0), (0, 2), (1, 2), (2, 2), (0, 1), (1, 3)],
        );
        let children = move_unit(&graph, &genes, Unit::Node(0), Goals::Cells, &mut Random::new(1), 100);
        // The middle row of t on the row of n, in the column before it.
        let child = child_named(&children, "move_unit flow group t→0,2 ⇄ a,b,c");
        assert_eq!(cells_of(&graph, child), vec![(0, 2), (0, 0), (1, 0), (2, 0), (0, 1), (1, 3)]);
        // A covered cell names the same unit; every child is a valid placement with t whole.
        let by_covered = move_unit(&graph, &genes, Unit::Node(7), Goals::Cells, &mut Random::new(1), 100);
        assert_eq!(by_covered.len(), children.len());
        for child in &children {
            assert!(placement_is_valid(&graph, child), "{}", child.operation);
            assert!(crate::flows::rigid_groups_hold(&graph, child), "{}", child.operation);
        }
        // The best children stay, as for a node of one cell.
        assert_eq!(move_unit(&graph, &genes, Unit::Node(0), Goals::Cells, &mut Random::new(1), 2).len(), 2);
    }

    /// A tall node trades places with the stack beside it, with a tall node of its height and with the node under
    /// it; a node of one cell trades with a tall node beside it.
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
        // A tall node and a node of one cell, of three cells together.
        let child = child_named(&children, "move_unit trade group t→0,1 ⇄ u,a");
        assert_eq!(cells_of(&graph, child), vec![(0, 1), (3, 0), (0, 0), (2, 0), (0, 2)]);
        // A tall node of the same height.
        let child = child_named(&children, "move_unit trade group t→0,2 ⇄ v");
        assert_eq!(cells_of(&graph, child), vec![(0, 2), (3, 0), (0, 1), (2, 1), (0, 0)]);
        // The node under it: t steps down by the two cells of w, and w stands whole above it.
        let child = child_named(&children, "move_unit trade group t→2,0 ⇄ w");
        assert_eq!(cells_of(&graph, child), vec![(2, 0), (0, 0), (0, 1), (2, 1), (0, 2)]);
        for child in &children {
            assert!(placement_is_valid(&graph, child), "{}", child.operation);
        }
        // The node of one cell beside the bottom row of t: t comes into its column.
        let children = move_unit(&graph, &genes, Unit::Node(3), Goals::Trade, &mut Random::new(1), 100);
        let child = child_named(&children, "move_unit trade node a ⇄ t row");
        assert_eq!(cells_of(&graph, child), vec![(0, 1), (3, 0), (0, 0), (2, 0), (0, 2)]);
        // And right under u in one column: u steps over it.
        let child = child_named(&children, "move_unit trade node a ⇄ u column");
        assert_eq!(cells_of(&graph, child), vec![(0, 0), (3, 0), (1, 1), (0, 1), (0, 2)]);
    }

    /// A group of strict flows moves as before: a shift by a cell, never a target cell, never a trade, never pushed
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
        for goals in [Goals::Cells, Goals::Trade, Goals::All] {
            let children = move_unit(&graph, &genes, Unit::Node(0), goals, &mut Random::new(1), 100);
            assert!(!children.is_empty());
            for child in &children {
                assert!(child.operation.starts_with("move_unit near group d "), "{}", child.operation);
                assert!(crate::flows::rigid_groups_hold(&graph, child));
            }
            // No node and no tall node takes a cell of the group.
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
        // a steps right into the lower cell of t; t steps right whole.
        let child = compact(&graph, &genes, CompactScope::Unit(1), 0, 1, false).unwrap();
        assert_eq!(child.operation, "compact unit a right chain");
        assert_eq!(cells_of(&graph, &child), vec![(0, 0), (1, 1), (0, 2), (3, 2)]);
        assert!(placement_is_valid(&graph, &child));
        // Without a chain the cell is not free.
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
        assert_eq!(cells_of(&graph, &child), vec![(1, 0), (2, 0), (4, 0), (0, 1), (4, 1)]);
    }
}
