//! Flows: ordered chains of nodes and containers from the spec (`flows`).
//!
//! A flow item in cells is a rectangle: a node is one cell, a container is the cells of all its nodes.
//! Order is strict: a placement where an item is out of place relative to the previous one
//! is invalid. Flow containers with `same_size` get rectangles of one size: the frame stretches
//! to the common size, and the stretched rectangle is checked for foreign nodes and overlaps like a regular one.
//! Repair moves an offending item into the nearest valid band, inserting empty rows or columns.

use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::sizes::CellRect;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Flow order kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowKind {
    /// The next item is strictly to the right; any row.
    LeftToRight,
    /// The next item is strictly below; any column.
    TopToBottom,
    /// To the right or below, but never to the left or above.
    LeftToRightTopToBottom,
    /// The search picks the kind: a flow gene.
    Auto,
    /// Strict: every next item stands in the next cell below, in the same column.
    Column,
    /// Strict: every next item stands in the next cell to the right, in the same row.
    Row,
}

/// Kinds `auto` chooses from.
pub const CONCRETE_KINDS: [FlowKind; 3] = [
    FlowKind::LeftToRight,
    FlowKind::TopToBottom,
    FlowKind::LeftToRightTopToBottom,
];

impl FlowKind {
    pub fn parse(text: &str) -> Option<FlowKind> {
        Some(match text {
            "left-to-right" => FlowKind::LeftToRight,
            "top-to-bottom" => FlowKind::TopToBottom,
            "left-to-right-top-to-bottom" => FlowKind::LeftToRightTopToBottom,
            "auto" => FlowKind::Auto,
            "column" => FlowKind::Column,
            "row" => FlowKind::Row,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            FlowKind::LeftToRight => "left-to-right",
            FlowKind::TopToBottom => "top-to-bottom",
            FlowKind::LeftToRightTopToBottom => "left-to-right-top-to-bottom",
            FlowKind::Auto => "auto",
            FlowKind::Column => "column",
            FlowKind::Row => "row",
        }
    }

    /// A strict kind: the items stand in neighbouring cells of one line, with no choice left to the search.
    pub fn is_strict(self) -> bool {
        matches!(self, FlowKind::Column | FlowKind::Row)
    }
}

/// Kind names for the error about an unknown kind.
pub const KIND_NAMES: &str =
    "left-to-right, top-to-bottom, left-to-right-top-to-bottom, auto, column, row";

/// A rigid group: nodes joined by strict flows that share items. The cells of its nodes relative to the top-left
/// corner of the group are fixed by the spec; a layout may only move the group as a whole. A tall node with the
/// cells it covers is a rigid group too: a column of one node.
#[derive(Debug, Clone)]
pub struct RigidGroup {
    pub nodes: Vec<usize>,
    /// Row and column of each node relative to the top-left corner, in the order of `nodes`.
    pub cells: Vec<(i32, i32)>,
    pub height: i32,
    pub width: i32,
}

/// A rigid group unfolded from the spec: item ids with their relative row and column.
#[derive(Debug, Clone, PartialEq)]
pub struct UnfoldedGroup {
    pub cells: Vec<(String, i32, i32)>,
}

/// Unfolds strict flows into rigid groups.
///
/// Strict flows that share items form one group. Inside a group the parent flow is laid first and the child flows
/// hang on its items. The root is a flow whose first item belongs to no other strict flow; among such flows, or
/// among all when there is none, the one the most other flows start from; then the first in spec order. After the
/// root, again and again, the next flow is the first one in spec order whose first item already has a cell, and
/// only when there is none — the first one with any item placed.
/// The cells do not depend on that order; the order decides the order of the nodes and the flow an error names.
///
/// Every item stands in the next cell of its line. When such cells collide and the flows of the group form a
/// tree, the flows give way to what hangs on their items (`unfold_tree`).
///
/// Errors: a cycle of strict flows, one item with two different cells, two items in one cell, two flows of one
/// kind from one item, a flow from the middle of a flow of its kind.
pub fn unfold_strict(flows: &[crate::spec::SpecFlow]) -> Result<Vec<UnfoldedGroup>, String> {
    let strict: Vec<(usize, FlowKind)> = flows
        .iter()
        .enumerate()
        .filter_map(|(index, flow)| FlowKind::parse(&flow.kind).filter(|kind| kind.is_strict()).map(|kind| (index, kind)))
        .collect();
    if strict.is_empty() {
        return Ok(Vec::new());
    }
    strict_cycle(flows, &strict)?;
    let mut flows_of_item: HashMap<&str, Vec<usize>> = HashMap::new();
    for &(index, _) in &strict {
        for item in &flows[index].items {
            flows_of_item.entry(item.as_str()).or_default().push(index);
        }
    }
    let kind_of_flow: HashMap<usize, FlowKind> = strict.iter().copied().collect();
    let mut done: HashSet<usize> = HashSet::new();
    let mut groups = Vec::new();
    for &(start, _) in &strict {
        if done.contains(&start) {
            continue;
        }
        // Flows of the group: reachable from the start flow over shared items, in spec order.
        let mut members = vec![start];
        let mut seen: HashSet<usize> = HashSet::from([start]);
        let mut next = 0;
        while next < members.len() {
            for item in &flows[members[next]].items {
                for &other in &flows_of_item[item.as_str()] {
                    if seen.insert(other) {
                        members.push(other);
                    }
                }
            }
            next += 1;
        }
        members.sort_unstable();
        for &flow in &members {
            done.insert(flow);
        }
        let cells = match unfold_tight(flows, &members, &kind_of_flow, &flows_of_item) {
            Ok(cells) => cells,
            // The tight cells collide: a tree of flows spreads, anything else is an error.
            Err(error) => match unfold_tree(flows, &members, &kind_of_flow) {
                Some(spread) => spread?,
                None => return Err(error),
            },
        };
        groups.push(UnfoldedGroup { cells });
    }
    Ok(groups)
}

/// Cells of one group with every item in the next cell of its line: the root flow from cell (0, 0), then the
/// flows hanging on placed items. Errors: one item with two different cells, two items in one cell.
fn unfold_tight(
    flows: &[crate::spec::SpecFlow],
    members: &[usize],
    kind_of_flow: &HashMap<usize, FlowKind>,
    flows_of_item: &HashMap<&str, Vec<usize>>,
) -> Result<Vec<(String, i32, i32)>, String> {
    // The root: a flow whose first item belongs to no other strict flow; among them, or among all when
    // there is none, the one the most other flows start from; then the first in spec order.
    let anchored = |flow: usize| flows_of_item[flows[flow].items[0].as_str()].len() > 1;
    let children = |flow: usize| {
        members
            .iter()
            .filter(|&&other| other != flow && flows[flow].items.contains(&flows[other].items[0]))
            .count()
    };
    let free: Vec<usize> = members.iter().copied().filter(|&flow| !anchored(flow)).collect();
    let candidates = if free.is_empty() { members } else { &free[..] };
    let most = candidates.iter().map(|&flow| children(flow)).max().unwrap_or(0);
    let root = candidates.iter().copied().find(|&flow| children(flow) == most).unwrap_or(members[0]);
    // Cell and the flow that gave it, by item; items in the order they were placed.
    let mut cell_of: HashMap<&str, ((i32, i32), usize)> = HashMap::new();
    let mut item_at: HashMap<(i32, i32), (&str, usize)> = HashMap::new();
    let mut order: Vec<&str> = Vec::new();
    let mut pending: Vec<usize> = members.to_vec();
    let mut current = Some(root);
    while let Some(flow) = current {
        pending.retain(|&other| other != flow);
        let items = &flows[flow].items;
        let anchor = items.iter().position(|item| cell_of.contains_key(item.as_str()));
        let (anchor_position, anchor_cell) = match anchor {
            Some(position) => (position as i32, cell_of[items[position].as_str()].0),
            None => (0, (0, 0)),
        };
        for (position, item) in items.iter().enumerate() {
            let step = position as i32 - anchor_position;
            let cell = match kind_of_flow[&flow] {
                FlowKind::Column => (anchor_cell.0 + step, anchor_cell.1),
                _ => (anchor_cell.0, anchor_cell.1 + step),
            };
            if let Some(&(known, other)) = cell_of.get(item.as_str()) {
                if known != cell {
                    return Err(format!(
                        "strict flows {} and {}: item {item} gets two cells, row {} column {} and row {} column {}, relative to {}",
                        flows[other].id, flows[flow].id, known.0, known.1, cell.0, cell.1, flows[root].items[0]
                    ));
                }
                continue;
            }
            if let Some(&(occupant, other)) = item_at.get(&cell) {
                return Err(format!(
                    "strict flows {} and {}: items {occupant} and {item} take one cell",
                    flows[other].id, flows[flow].id
                ));
            }
            cell_of.insert(item.as_str(), (cell, flow));
            item_at.insert(cell, (item.as_str(), flow));
            order.push(item.as_str());
        }
        let placed_first = |flow: &&usize| cell_of.contains_key(flows[**flow].items[0].as_str());
        let placed_any =
            |flow: &&usize| flows[**flow].items.iter().any(|item| cell_of.contains_key(item.as_str()));
        current = pending.iter().find(placed_first).or_else(|| pending.iter().find(placed_any)).copied();
    }
    let top = order.iter().map(|item| cell_of[item].0.0).min().unwrap_or(0);
    let left = order.iter().map(|item| cell_of[item].0.1).min().unwrap_or(0);
    Ok(order
        .iter()
        .map(|item| {
            let (row, column) = cell_of[item].0;
            (item.to_string(), row - top, column - left)
        })
        .collect())
}

/// Cells of an item with everything that hangs on it, relative to the item, and their height and width.
struct Body<'a> {
    cells: Vec<(&'a str, i32, i32)>,
    height: i32,
    width: i32,
}

impl<'a> Body<'a> {
    fn of(cells: Vec<(&'a str, i32, i32)>) -> Body<'a> {
        Body {
            height: cells.iter().map(|cell| cell.1).max().unwrap_or(0) + 1,
            width: cells.iter().map(|cell| cell.2).max().unwrap_or(0) + 1,
            cells,
        }
    }
}

/// Cells of one group whose flows form a tree: every flow starts from an item of another one, and no item
/// follows another item in two flows. A flow gives way to what hangs on its items: every item takes the
/// rectangle of everything hanging on it, and the next item stands right after that rectangle.
///
/// None — the flows are not a tree. Errors: two flows of one kind that start from one item, a flow that starts
/// from the middle of a flow of its kind.
fn unfold_tree(
    flows: &[crate::spec::SpecFlow],
    members: &[usize],
    kind_of_flow: &HashMap<usize, FlowKind>,
) -> Option<Result<Vec<(String, i32, i32)>, String>> {
    // The flow an item follows another item in, and the flows that start from an item.
    let mut line_of: HashMap<&str, usize> = HashMap::new();
    let mut starts: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut items: Vec<&str> = Vec::new();
    for &flow in members {
        for (position, item) in flows[flow].items.iter().enumerate() {
            if !items.contains(&item.as_str()) {
                items.push(item.as_str());
            }
            if position == 0 {
                starts.entry(item.as_str()).or_default().push(flow);
            } else if line_of.insert(item.as_str(), flow).is_some() {
                return None;
            }
        }
    }
    let mut roots = items.iter().filter(|&&item| !line_of.contains_key(item));
    let (Some(&root), None) = (roots.next(), roots.next()) else {
        return None;
    };
    let line_name = |flow: usize| if kind_of_flow[&flow] == FlowKind::Column { "column" } else { "row" };
    for &item in &items {
        let hanging = starts.get(item).map(Vec::as_slice).unwrap_or(&[]);
        for (index, &flow) in hanging.iter().enumerate() {
            let kind = kind_of_flow[&flow];
            if let Some(&other) = hanging[..index].iter().find(|&&other| kind_of_flow[&other] == kind) {
                return Some(Err(format!(
                    "strict flows {} and {}: two {} flows start from item {item}",
                    flows[other].id,
                    flows[flow].id,
                    line_name(flow)
                )));
            }
            if let Some(&line) = line_of.get(item)
                && kind_of_flow[&line] == kind
                && flows[line].items.last().map(String::as_str) != Some(item)
            {
                return Some(Err(format!(
                    "strict flows {} and {}: a {} flow starts from item {item} in the middle of another {} flow",
                    flows[line].id,
                    flows[flow].id,
                    line_name(flow),
                    line_name(flow)
                )));
            }
        }
    }
    // The items of a flow after its first one, each with its body, the first of them `lead` cells along the line.
    fn line<'a>(
        flows: &'a [crate::spec::SpecFlow],
        kind_of_flow: &HashMap<usize, FlowKind>,
        starts: &HashMap<&'a str, Vec<usize>>,
        flow: usize,
        lead: i32,
    ) -> Vec<(&'a str, i32, i32)> {
        let kind = kind_of_flow[&flow];
        let mut cells = Vec::new();
        let mut position = lead;
        for item in &flows[flow].items[1..] {
            let body = body(flows, kind_of_flow, starts, item.as_str(), Some(kind));
            for &(inner, row, column) in &body.cells {
                cells.push(match kind {
                    FlowKind::Column => (inner, row + position, column),
                    _ => (inner, row, column + position),
                });
            }
            position += if kind == FlowKind::Column { body.height } else { body.width };
        }
        cells
    }
    // An item with the row and the column that start from it. One of the two hangs on the item, in the next
    // cell; the other is the level of the item and gives way to the rectangle of the hanging one. The flow that
    // hangs continues the line the item came by; at the root, the level is the flow written first.
    fn body<'a>(
        flows: &'a [crate::spec::SpecFlow],
        kind_of_flow: &HashMap<usize, FlowKind>,
        starts: &HashMap<&'a str, Vec<usize>>,
        item: &'a str,
        came_by: Option<FlowKind>,
    ) -> Body<'a> {
        let mut hanging: Vec<usize> = starts.get(item).cloned().unwrap_or_default();
        if let Some(kind) = came_by {
            hanging.sort_by_key(|flow| kind_of_flow[flow] != kind);
        } else {
            hanging.reverse();
        }
        let mut cells = vec![(item, 0, 0)];
        for (index, &flow) in hanging.iter().enumerate() {
            let taken = Body::of(cells.clone());
            let lead = match kind_of_flow[&flow] {
                _ if index == 0 => 1,
                FlowKind::Column => taken.height,
                _ => taken.width,
            };
            cells.extend(line(flows, kind_of_flow, starts, flow, lead));
        }
        Body::of(cells)
    }
    let group = body(flows, kind_of_flow, &starts, root, None);
    Some(Ok(group.cells.iter().map(|&(item, row, column)| (item.to_string(), row, column)).collect()))
}

/// A cycle of strict flows: following the rows to the right, or the columns down, comes back to the same item.
fn strict_cycle(flows: &[crate::spec::SpecFlow], strict: &[(usize, FlowKind)]) -> Result<(), String> {
    for axis in [FlowKind::Row, FlowKind::Column] {
        let mut next: HashMap<&str, Vec<(&str, usize)>> = HashMap::new();
        let mut items: Vec<&str> = Vec::new();
        for &(index, kind) in strict {
            if kind != axis {
                continue;
            }
            for pair in flows[index].items.windows(2) {
                next.entry(pair[0].as_str()).or_default().push((pair[1].as_str(), index));
                items.push(pair[0].as_str());
            }
        }
        // 1 — on the current path, 2 — finished.
        let mut state: HashMap<&str, u8> = HashMap::new();
        for &start in &items {
            if state.contains_key(start) {
                continue;
            }
            let mut stack: Vec<(&str, usize)> = vec![(start, 0)];
            state.insert(start, 1);
            while let Some(&(item, position)) = stack.last() {
                let Some(&(target, flow)) = next.get(item).and_then(|targets| targets.get(position)) else {
                    state.insert(item, 2);
                    stack.pop();
                    continue;
                };
                stack.last_mut().expect("stack is not empty").1 += 1;
                match state.get(target) {
                    Some(1) => {
                        return Err(format!(
                            "strict flows form a cycle: flow {}, item {target}",
                            flows[flow].id
                        ));
                    }
                    Some(_) => {}
                    None => {
                        state.insert(target, 1);
                        stack.push((target, 0));
                    }
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowItem {
    Node(usize),
    Container(usize),
}

#[derive(Debug, Clone)]
pub struct Flow {
    pub id: String,
    pub kind: FlowKind,
    pub items: Vec<FlowItem>,
    pub same_size: bool,
    /// Strict flows: the cell of every item along the line, counted from the first item. Items stand in
    /// neighbouring cells unless the flow gives way to what hangs on them. Empty for the other kinds.
    pub offsets: Vec<i32>,
}

/// A strict fan: the relations of one node with two or more items of one strict flow, in either direction.
/// The node may be an item of the flow itself: the head of a column with relations to the items under it.
#[derive(Debug, Clone)]
pub struct StrictFan {
    pub node: usize,
    pub flow: usize,
    pub edges: Vec<usize>,
}

/// The sides a strict fan keeps, by the cells of the layout: the side of the node and the one side of every item.
/// Sides: 0 right, 1 bottom, 2 left, 3 top.
///
/// The trunk runs along the line of the flow: to the left of a column, above a row. A node on the line itself —
/// in the column of a column, in the row of a row — leaves by the side of the trunk. A node off the line faces
/// it, and the items turn to the node when it stands past the line: to the right of a column, below a row.
pub fn strict_fan_sides(graph: &DiagramGraph, genes: &Genes, fan: &StrictFan) -> (usize, usize) {
    let flow = &graph.flows[fan.flow];
    let FlowItem::Node(first) = flow.items[0] else {
        unreachable!("a strict flow takes nodes");
    };
    let (before, after, node, line) = match flow.kind {
        FlowKind::Column => (2, 0, genes.column[fan.node], genes.column[first]),
        _ => (3, 1, genes.row[fan.node], genes.row[first]),
    };
    match node.cmp(&line) {
        std::cmp::Ordering::Equal => (before, before),
        std::cmp::Ordering::Less => (after, before),
        std::cmp::Ordering::Greater => (before, after),
    }
}

/// Room the trunks of the strict fans need: corridor index → rails, between columns and between rows.
/// The trunk runs in the corridor the items face, past the straight pieces of their ports and of the ports across
/// the corridor, so the corridor holds both pieces and a rail between them.
pub fn strict_trunk_needs(
    graph: &DiagramGraph,
    genes: &Genes,
    port_straight: i32,
) -> (HashMap<i32, i32>, HashMap<i32, i32>) {
    let (mut columns, mut rows) = (HashMap::new(), HashMap::new());
    for fan in &graph.strict_fans {
        let (_, item_side) = strict_fan_sides(graph, genes, fan);
        let FlowItem::Node(first) = graph.flows[fan.flow].items[0] else {
            continue;
        };
        let (needs, corridor) = match item_side {
            0 => (&mut columns, genes.column[first] + 1),
            2 => (&mut columns, genes.column[first]),
            1 => (&mut rows, genes.row[first] + 1),
            _ => (&mut rows, genes.row[first]),
        };
        needs.insert(corridor, 2 * port_straight + 1);
    }
    (columns, rows)
}

/// The sides a relation of a strict fan must not take: every side but the fan's one, at each end.
pub fn strict_avoided_sides(graph: &DiagramGraph, genes: &Genes, edge: usize) -> Option<crate::genes::AvoidedSides> {
    let fan = &graph.strict_fans[graph.strict_fan_of_edge[edge]?];
    let (node_side, item_side) = strict_fan_sides(graph, genes, fan);
    let (source_side, target_side) =
        if graph.edges[edge].source == fan.node { (node_side, item_side) } else { (item_side, node_side) };
    Some(crate::genes::AvoidedSides {
        outgoing: (0..4).filter(|&side| side != source_side).collect(),
        incoming: (0..4).filter(|&side| side != target_side).collect(),
    })
}

/// Flow kind in the layout: set by the spec or, for `auto`, chosen by the gene.
pub fn kind_of(graph: &DiagramGraph, genes: &Genes, flow: usize) -> FlowKind {
    match graph.flows[flow].kind {
        FlowKind::Auto => genes
            .flow_kinds
            .get(flow)
            .copied()
            .filter(|kind| *kind != FlowKind::Auto)
            .unwrap_or(FlowKind::LeftToRight),
        kind => kind,
    }
}

/// Nodes of a flow item.
pub fn item_nodes(graph: &DiagramGraph, item: FlowItem) -> Vec<usize> {
    match item {
        FlowItem::Node(node) => vec![node],
        FlowItem::Container(container) => graph.containers[container].all_nodes.clone(),
    }
}

fn bounding(nodes: impl Iterator<Item = usize>, row: &[i32], column: &[i32]) -> Option<CellRect> {
    let mut rect: Option<CellRect> = None;
    for node in nodes {
        let r = rect.get_or_insert(CellRect {
            first_row: row[node],
            last_row: row[node],
            first_column: column[node],
            last_column: column[node],
        });
        r.first_row = r.first_row.min(row[node]);
        r.last_row = r.last_row.max(row[node]);
        r.first_column = r.first_column.min(column[node]);
        r.last_column = r.last_column.max(column[node]);
    }
    rect
}

fn union(a: CellRect, b: CellRect) -> CellRect {
    CellRect {
        first_row: a.first_row.min(b.first_row),
        last_row: a.last_row.max(b.last_row),
        first_column: a.first_column.min(b.first_column),
        last_column: a.last_column.max(b.last_column),
    }
}

/// Container rectangles from placed nodes with `same_size` stretching: None — no node of the
/// container is placed. A stretched container grows its ancestors.
pub fn container_rects_among(
    graph: &DiagramGraph,
    genes: &Genes,
    placed: &[bool],
) -> Vec<Option<CellRect>> {
    let (row, column) = (&genes.row, &genes.column);
    let mut rects: Vec<Option<CellRect>> = graph
        .containers
        .iter()
        .map(|container| {
            bounding(
                container
                    .all_nodes
                    .iter()
                    .copied()
                    .filter(|&node| placed[node]),
                row,
                column,
            )
        })
        .collect();
    let mut stretched = false;
    for (index, flow) in graph.flows.iter().enumerate() {
        if !flow.same_size {
            continue;
        }
        let members: Vec<usize> = flow
            .items
            .iter()
            .filter_map(|item| match *item {
                FlowItem::Container(container) if rects[container].is_some() => Some(container),
                _ => None,
            })
            .collect();
        if members.len() < 2 {
            continue;
        }
        let kind = kind_of(graph, genes, index);
        let all: Vec<CellRect> = members.iter().map(|&c| rects[c].unwrap()).collect();
        let first_row = all.iter().map(|r| r.first_row).min().unwrap();
        let last_row = all.iter().map(|r| r.last_row).max().unwrap();
        let first_column = all.iter().map(|r| r.first_column).min().unwrap();
        let last_column = all.iter().map(|r| r.last_column).max().unwrap();
        let height = all.iter().map(|r| r.last_row - r.first_row).max().unwrap();
        let width = all
            .iter()
            .map(|r| r.last_column - r.first_column)
            .max()
            .unwrap();
        for &container in &members {
            let rect = rects[container].as_mut().unwrap();
            match kind {
                // Left to right — a shared row band: one height, aligned top and bottom.
                FlowKind::LeftToRight => {
                    rect.first_row = first_row;
                    rect.last_row = last_row;
                }
                // Top to bottom — a shared column band.
                FlowKind::TopToBottom => {
                    rect.first_column = first_column;
                    rect.last_column = last_column;
                }
                // Other kinds — one size on both axes from the top-left corner.
                _ => {
                    rect.last_row = rect.first_row + height;
                    rect.last_column = rect.first_column + width;
                }
            }
        }
        stretched = true;
    }
    if stretched {
        // Ancestors enclose stretched descendants: inner containers first.
        let mut order: Vec<usize> = (0..graph.containers.len()).collect();
        order.sort_by_key(|&container| graph.containers[container].nesting_height);
        for container in order {
            if let (Some(parent), Some(rect)) =
                (graph.containers[container].parent, rects[container])
            {
                rects[parent] = Some(match rects[parent] {
                    Some(parent_rect) => union(parent_rect, rect),
                    None => rect,
                });
            }
        }
    }
    rects
}

/// Rectangles of all containers with `same_size` stretching.
pub fn container_rects(graph: &DiagramGraph, genes: &Genes) -> Vec<CellRect> {
    container_rects_among(graph, genes, &vec![true; graph.nodes.len()])
        .into_iter()
        .map(|rect| rect.expect("container is not empty"))
        .collect()
}

/// Cells of a flow item: the rectangle of a container, the cell of a node with the rows it covers under it.
fn item_rect(
    graph: &DiagramGraph,
    item: FlowItem,
    genes: &Genes,
    rects: &[Option<CellRect>],
    placed: &[bool],
) -> Option<CellRect> {
    match item {
        FlowItem::Node(node) => placed[node].then(|| CellRect {
            first_row: genes.row[node],
            last_row: genes.row[node] + graph.span_of(node) - 1,
            first_column: genes.column[node],
            last_column: genes.column[node],
        }),
        FlowItem::Container(container) => rects[container],
    }
}

/// Whether b stands in its place after a.
pub fn follows(kind: FlowKind, a: &CellRect, b: &CellRect) -> bool {
    let right = b.first_column > a.last_column;
    let below = b.first_row > a.last_row;
    match kind {
        FlowKind::LeftToRight => right,
        FlowKind::TopToBottom => below,
        FlowKind::LeftToRightTopToBottom => {
            (right && b.first_row >= a.first_row) || (below && b.first_column >= a.first_column)
        }
        FlowKind::Auto => right || below,
        FlowKind::Column | FlowKind::Row => follows_strictly(kind, a, b, 1),
    }
}

/// Whether b stands `steps` cells after a on the line of a strict flow: same column and `steps` rows below for
/// `column`, same row and `steps` columns to the right for `row`. The items of a strict flow are nodes, and the
/// steps run between their first cells: a tall item keeps its place by its top cell, the rows it covers are in
/// the steps to the next item.
fn follows_strictly(kind: FlowKind, a: &CellRect, b: &CellRect, steps: i32) -> bool {
    match kind {
        FlowKind::Column => a.first_column == b.first_column && b.first_row == a.first_row + steps,
        _ => a.first_row == b.first_row && b.first_column == a.first_column + steps,
    }
}

/// The order of all flows holds for placed nodes. Unplaced items are skipped.
pub fn flows_valid_among(
    graph: &DiagramGraph,
    genes: &Genes,
    rects: &[Option<CellRect>],
    placed: &[bool],
) -> bool {
    first_violation(graph, genes, rects, placed).is_none()
}

/// The first violation: the flow and the index of the item that is out of place.
fn first_violation(
    graph: &DiagramGraph,
    genes: &Genes,
    rects: &[Option<CellRect>],
    placed: &[bool],
) -> Option<(usize, usize, usize)> {
    for (index, flow) in graph.flows.iter().enumerate() {
        let kind = kind_of(graph, genes, index);
        let mut previous: Option<(usize, CellRect)> = None;
        for (position, &item) in flow.items.iter().enumerate() {
            let Some(rect) = item_rect(graph, item, genes, rects, placed) else {
                continue;
            };
            // A strict flow counts the cells between placed items: the unplaced ones in between keep their cells.
            if let Some((previous_position, previous_rect)) = previous
                && !(if kind.is_strict() {
                    follows_strictly(kind, &previous_rect, &rect, flow.offsets[position] - flow.offsets[previous_position])
                } else {
                    follows(kind, &previous_rect, &rect)
                })
            {
                return Some((index, previous_position, position));
            }
            previous = Some((position, rect));
        }
    }
    None
}

/// Size difference of neighbouring flow containers without `same_size`, in cells: left to right — height,
/// top to bottom — width, other kinds — both. Returns container pairs and the difference.
pub fn size_mismatches(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    for (index, flow) in graph.flows.iter().enumerate() {
        if flow.same_size {
            continue;
        }
        let kind = kind_of(graph, genes, index);
        let containers: Vec<usize> = flow
            .items
            .iter()
            .filter_map(|item| match *item {
                FlowItem::Container(container) => Some(container),
                FlowItem::Node(_) => None,
            })
            .collect();
        for pair in containers.windows(2) {
            let rect = |container: usize| {
                bounding(
                    graph.containers[container].all_nodes.iter().copied(),
                    &genes.row,
                    &genes.column,
                )
                .expect("container is not empty")
            };
            let (a, b) = (rect(pair[0]), rect(pair[1]));
            let height = ((a.last_row - a.first_row) - (b.last_row - b.first_row)).abs();
            let width = ((a.last_column - a.first_column) - (b.last_column - b.first_column)).abs();
            let difference = match kind {
                FlowKind::LeftToRight => height,
                FlowKind::TopToBottom => width,
                _ => height + width,
            };
            if difference > 0 {
                out.push((pair[0], pair[1], difference));
            }
        }
    }
    out
}

/// Neighbouring flow containers that do not start on one line: side by side — their top rows differ, one below the
/// other — their left columns differ. A flow of sections reads along one line. Returns the container pairs.
pub fn line_mismatches(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for flow in &graph.flows {
        let containers: Vec<usize> = flow
            .items
            .iter()
            .filter_map(|item| match *item {
                FlowItem::Container(container) => Some(container),
                FlowItem::Node(_) => None,
            })
            .collect();
        for pair in containers.windows(2) {
            let rect = |container: usize| {
                bounding(
                    graph.containers[container].all_nodes.iter().copied(),
                    &genes.row,
                    &genes.column,
                )
                .expect("container is not empty")
            };
            let (a, b) = (rect(pair[0]), rect(pair[1]));
            let beside = b.first_column > a.last_column || a.first_column > b.last_column;
            let below = b.first_row > a.last_row || a.first_row > b.last_row;
            let off = if beside {
                a.first_row != b.first_row
            } else if below {
                a.first_column != b.first_column
            } else {
                false
            };
            if off {
                out.push((pair[0], pair[1]));
            }
        }
    }
    out
}

/// Distance between cell spans: 0 — the spans overlap, otherwise the number of steps from one to the other.
fn span_distance(a_first: i32, a_last: i32, b_first: i32, b_last: i32) -> i32 {
    (b_first - a_last).max(a_first - b_last).max(0)
}

/// Gap of b after a in cells: empty cells between them along the flow axis plus the offset across it.
/// Adjacent and on one line — 0.
pub fn gap(kind: FlowKind, a: &CellRect, b: &CellRect) -> i32 {
    let across_rows = span_distance(a.first_row, a.last_row, b.first_row, b.last_row);
    let across_columns =
        span_distance(a.first_column, a.last_column, b.first_column, b.last_column);
    let horizontal = (across_columns - 1).max(0) + across_rows;
    let vertical = (across_rows - 1).max(0) + across_columns;
    match kind {
        FlowKind::LeftToRight | FlowKind::Row => horizontal,
        FlowKind::TopToBottom | FlowKind::Column => vertical,
        _ => horizontal.min(vertical),
    }
}

/// Gaps between neighbouring flow items: flow, indexes of items a and b, gap in cells.
pub fn gaps(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, usize, usize, i32)> {
    if graph.flows.is_empty() {
        return Vec::new();
    }
    let placed = vec![true; graph.nodes.len()];
    let rects = container_rects_among(graph, genes, &placed);
    let mut out = Vec::new();
    for (index, flow) in graph.flows.iter().enumerate() {
        let kind = kind_of(graph, genes, index);
        // A strict flow keeps the cells of its rigid group: the room it leaves for lower flows is not a gap.
        if kind.is_strict() {
            continue;
        }
        for (position, pair) in flow.items.windows(2).enumerate() {
            let a = item_rect(graph, pair[0], genes, &rects, &placed).expect("item is placed");
            let b = item_rect(graph, pair[1], genes, &rects, &placed).expect("item is placed");
            let gap = gap(kind, &a, &b);
            if gap > 0 {
                out.push((index, position, position + 1, gap));
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Right,
    Down,
}

/// Moves item b as a whole into the band right after a: right — columns after a's last column,
/// down — rows after a's last row. The band is cleared by inserting empty columns or rows;
/// insertion is monotonic and keeps the relations between the other items.
fn move_after(
    graph: &DiagramGraph,
    genes: &mut Genes,
    kind: FlowKind,
    a: &CellRect,
    b_item: FlowItem,
    direction: Direction,
) {
    // A node of a rigid group takes the whole group along.
    let mut moved = item_nodes(graph, b_item);
    for index in 0..moved.len() {
        if let Some(group) = graph.rigid_of_node[moved[index]] {
            for &node in &graph.rigid_groups[group].nodes {
                if !moved.contains(&node) {
                    moved.push(node);
                }
            }
        }
    }
    let moved_set: HashSet<usize> = moved.iter().copied().collect();
    let b = bounding(moved.iter().copied(), &genes.row, &genes.column).expect("item is not empty");
    let (width, height) = (
        b.last_column - b.first_column + 1,
        b.last_row - b.first_row + 1,
    );
    match direction {
        Direction::Right => {
            let start = a.last_column + 1;
            for node in 0..genes.column.len() {
                if !moved_set.contains(&node) && genes.column[node] >= start {
                    genes.column[node] += width;
                }
            }
            // Row: left to right — unchanged; sector — not above a.
            let row_shift = match kind {
                FlowKind::LeftToRightTopToBottom => (a.first_row - b.first_row).max(0),
                _ => 0,
            };
            for &node in &moved {
                genes.column[node] = genes.column[node] - b.first_column + start;
                genes.row[node] += row_shift;
            }
        }
        Direction::Down => {
            let start = a.last_row + 1;
            for node in 0..genes.row.len() {
                if !moved_set.contains(&node) && genes.row[node] >= start {
                    genes.row[node] += height;
                }
            }
            let column_shift = match kind {
                FlowKind::LeftToRightTopToBottom => (a.first_column - b.first_column).max(0),
                _ => 0,
            };
            for &node in &moved {
                genes.row[node] = genes.row[node] - b.first_row + start;
                genes.column[node] += column_shift;
            }
        }
    }
}

/// Every rigid group stands in its relative cells: the group may be moved only as a whole.
pub fn rigid_groups_hold(graph: &DiagramGraph, genes: &Genes) -> bool {
    graph.rigid_groups.iter().all(|group| {
        let top = genes.row[group.nodes[0]] - group.cells[0].0;
        let left = genes.column[group.nodes[0]] - group.cells[0].1;
        group
            .nodes
            .iter()
            .zip(&group.cells)
            .all(|(&node, &(row, column))| genes.row[node] == top + row && genes.column[node] == left + column)
    })
}

/// Puts a rigid group back into its relative cells: the first node keeps its cell, the group stands in fresh
/// empty columns inserted at its left edge, so it lands on no other node.
fn snap_group(graph: &DiagramGraph, genes: &mut Genes, group: usize) {
    let group = &graph.rigid_groups[group];
    let first = group.nodes[0];
    let top = genes.row[first] - group.cells[0].0;
    let left = genes.column[first] - group.cells[0].1;
    for node in 0..genes.column.len() {
        if !group.nodes.contains(&node) && genes.column[node] >= left {
            genes.column[node] += group.width;
        }
    }
    for (&node, &(row, column)) in group.nodes.iter().zip(&group.cells) {
        genes.row[node] = top + row;
        genes.column[node] = left + column;
    }
}

/// Repair direction: the one where the item moves less.
fn repair_direction(kind: FlowKind, a: &CellRect, b: &CellRect) -> Direction {
    match kind {
        FlowKind::LeftToRight => Direction::Right,
        FlowKind::TopToBottom => Direction::Down,
        _ => {
            let right_cost =
                (a.last_column + 1 - b.first_column).max(0) + (a.first_row - b.first_row).max(0);
            let down_cost = (a.last_row + 1 - b.first_row).max(0)
                + if kind == FlowKind::LeftToRightTopToBottom {
                    (a.first_column - b.first_column).max(0)
                } else {
                    0
                };
            if right_cost <= down_cost {
                Direction::Right
            } else {
                Direction::Down
            }
        }
    }
}

/// Order repair: out-of-place items are moved one by one into the band after the previous one.
/// Empty rows and columns are removed; this keeps the order. Returns a valid placement or None.
pub fn repair(
    graph: &DiagramGraph,
    genes: &Genes,
    is_valid: impl Fn(&DiagramGraph, &Genes) -> bool,
) -> Option<Genes> {
    if graph.flows.is_empty() {
        return None;
    }
    let mut child = genes.child();
    let placed = vec![true; graph.nodes.len()];
    let limit = graph
        .flows
        .iter()
        .map(|flow| flow.items.len())
        .sum::<usize>()
        * 2
        + 2;
    for _ in 0..limit {
        let rects = container_rects_among(graph, &child, &placed);
        let Some((flow, previous, position)) = first_violation(graph, &child, &rects, &placed)
        else {
            break;
        };
        let kind = kind_of(graph, &child, flow);
        let items = &graph.flows[flow].items;
        if kind.is_strict() {
            if let FlowItem::Node(node) = items[position]
                && let Some(group) = graph.rigid_of_node[node]
            {
                snap_group(graph, &mut child, group);
                // The group may have gone above the first row.
                child.normalize();
                continue;
            }
            return None;
        }
        let a = item_rect(graph, items[previous], &child, &rects, &placed).expect("item is placed");
        let b = item_rect(graph, items[position], &child, &rects, &placed).expect("item is placed");
        move_after(
            graph,
            &mut child,
            kind,
            &a,
            items[position],
            repair_direction(kind, &a, &b),
        );
    }
    child.row = crate::placement::squeeze_empty_lines(&child.row);
    child.column = crate::placement::squeeze_empty_lines(&child.column);
    child.extra_row_rails.clear();
    child.extra_column_rails.clear();
    child.normalize();
    is_valid(graph, &child).then_some(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(first_row: i32, last_row: i32, first_column: i32, last_column: i32) -> CellRect {
        CellRect {
            first_row,
            last_row,
            first_column,
            last_column,
        }
    }

    #[test]
    fn follows_by_kind() {
        let a = rect(1, 1, 1, 1);
        let right = rect(1, 1, 2, 2);
        let right_up = rect(0, 0, 2, 2);
        let below_left = rect(2, 2, 0, 0);
        let below = rect(2, 2, 1, 1);
        assert!(follows(FlowKind::LeftToRight, &a, &right));
        assert!(follows(FlowKind::LeftToRight, &a, &right_up));
        assert!(!follows(FlowKind::LeftToRight, &a, &below));
        assert!(follows(FlowKind::TopToBottom, &a, &below_left));
        assert!(!follows(FlowKind::TopToBottom, &a, &right));
        assert!(follows(FlowKind::LeftToRightTopToBottom, &a, &right));
        assert!(follows(FlowKind::LeftToRightTopToBottom, &a, &below));
        assert!(!follows(FlowKind::LeftToRightTopToBottom, &a, &right_up));
        assert!(!follows(FlowKind::LeftToRightTopToBottom, &a, &below_left));
    }

    #[test]
    fn gap_by_kind() {
        let a = rect(1, 1, 1, 1);
        assert_eq!(gap(FlowKind::LeftToRight, &a, &rect(1, 1, 2, 2)), 0);
        assert_eq!(gap(FlowKind::LeftToRight, &a, &rect(0, 0, 2, 2)), 1);
        assert_eq!(gap(FlowKind::LeftToRight, &a, &rect(3, 3, 4, 4)), 4);
        assert_eq!(gap(FlowKind::LeftToRight, &a, &rect(0, 3, 3, 3)), 1);
        assert_eq!(gap(FlowKind::TopToBottom, &a, &rect(2, 2, 1, 1)), 0);
        assert_eq!(gap(FlowKind::TopToBottom, &a, &rect(4, 4, 0, 0)), 3);
        assert_eq!(
            gap(FlowKind::LeftToRightTopToBottom, &a, &rect(2, 2, 1, 1)),
            0
        );
    }

    fn strict_flows(flows: &[(&str, &str, &[&str])]) -> Vec<crate::spec::SpecFlow> {
        flows
            .iter()
            .map(|&(id, kind, items)| crate::spec::SpecFlow {
                id: id.to_string(),
                kind: kind.to_string(),
                items: items.iter().map(|item| item.to_string()).collect(),
                same_size: false,
            })
            .collect()
    }

    fn cells_of(group: &UnfoldedGroup) -> Vec<(&str, i32, i32)> {
        group.cells.iter().map(|(item, row, column)| (item.as_str(), *row, *column)).collect()
    }

    /// Folders in a row and files under each: the row of folders is the parent whatever the spec order.
    #[test]
    fn unfolds_children_under_the_parent_flow() {
        let expected = vec![("f1", 0, 0), ("f2", 0, 1), ("a", 1, 0), ("b", 2, 0), ("c", 1, 1)];
        let folders: (&str, &str, &[&str]) = ("folders", "row", &["f1", "f2"]);
        let first: (&str, &str, &[&str]) = ("first", "column", &["f1", "a", "b"]);
        let second: (&str, &str, &[&str]) = ("second", "column", &["f2", "c"]);
        for order in [[folders, first, second], [first, second, folders], [second, folders, first]] {
            let groups = unfold_strict(&strict_flows(&order)).unwrap();
            assert_eq!(groups.len(), 1);
            let mut cells = cells_of(&groups[0]);
            cells.sort_by_key(|&(_, row, column)| (column, row));
            let mut sorted = expected.clone();
            sorted.sort_by_key(|&(_, row, column)| (column, row));
            assert_eq!(cells, sorted);
            // The parent row is laid first: its items lead the group.
            assert_eq!(&groups[0].cells[0].0, "f1");
            assert_eq!(&groups[0].cells[1].0, "f2");
        }
    }

    /// A row and a column crossing in a shared item, and a grid closed by a second row, are valid.
    #[test]
    fn unfolds_cross_and_grid() {
        let cross = unfold_strict(&strict_flows(&[("r", "row", &["a", "x", "b"]), ("c", "column", &["t", "x", "d"])]))
            .unwrap();
        assert_eq!(cells_of(&cross[0]), vec![("a", 1, 0), ("x", 1, 1), ("b", 1, 2), ("t", 0, 1), ("d", 2, 1)]);
        let grid = unfold_strict(&strict_flows(&[
            ("top", "row", &["a", "b"]),
            ("left", "column", &["a", "c"]),
            ("right", "column", &["b", "d"]),
            ("bottom", "row", &["c", "d"]),
        ]))
        .unwrap();
        assert_eq!(cells_of(&grid[0]), vec![("a", 0, 0), ("b", 0, 1), ("c", 1, 0), ("d", 1, 1)]);
        // Flows without shared items are separate groups.
        let apart = unfold_strict(&strict_flows(&[("r", "row", &["a", "b"]), ("c", "column", &["x", "y"])])).unwrap();
        assert_eq!(apart.len(), 2);
    }

    #[test]
    fn rejects_item_with_two_cells() {
        let error = unfold_strict(&strict_flows(&[
            ("top", "row", &["a", "b", "c"]),
            ("left", "column", &["a", "d"]),
            ("bottom", "row", &["d", "e"]),
            ("right", "column", &["c", "e"]),
        ]))
        .unwrap_err();
        assert!(error.contains("item e gets two cells"), "{error}");
        assert!(error.contains("bottom") && error.contains("right"), "{error}");
    }

    #[test]
    fn rejects_two_items_in_one_cell() {
        let error = unfold_strict(&strict_flows(&[
            ("top", "row", &["a", "b"]),
            ("left", "column", &["a", "c"]),
            ("bottom", "row", &["c", "d"]),
            ("right", "column", &["x", "b", "e"]),
        ]))
        .unwrap_err();
        assert!(error.contains("items e and d take one cell"), "{error}");
        assert!(error.contains("bottom") && error.contains("right"), "{error}");
    }

    /// Three levels: the row of the upper level steps past the rows hanging under its items.
    #[test]
    fn spreads_a_tree_of_flows() {
        let flows = strict_flows(&[
            ("top", "row", &["d1", "d2"]),
            ("d1_under", "column", &["d1", "s1"]),
            ("d1_line", "row", &["s1", "s2"]),
            ("s1_list", "column", &["s1", "p1", "p2"]),
            ("s2_list", "column", &["s2", "q1"]),
            ("d2_under", "column", &["d2", "s3"]),
        ]);
        let groups = unfold_strict(&flows).unwrap();
        assert_eq!(groups.len(), 1);
        let mut cells = cells_of(&groups[0]);
        cells.sort();
        assert_eq!(
            cells,
            vec![("d1", 0, 0), ("d2", 0, 2), ("p1", 2, 0), ("p2", 3, 0), ("q1", 2, 1), ("s1", 1, 0), ("s2", 1, 1), ("s3", 1, 2)]
        );
        assert_eq!(&groups[0].cells[0].0, "d1");
        // The lowest level as rows: every upper row steps past them.
        let rows = strict_flows(&[
            ("top", "row", &["s1", "s2"]),
            ("s1_under", "column", &["s1", "p1"]),
            ("s1_line", "row", &["p1", "p2", "p3"]),
            ("s2_under", "column", &["s2", "q1"]),
            ("s2_line", "row", &["q1", "q2"]),
        ]);
        let groups = unfold_strict(&rows).unwrap();
        let mut cells = cells_of(&groups[0]);
        cells.sort();
        assert_eq!(
            cells,
            vec![("p1", 1, 0), ("p2", 1, 1), ("p3", 1, 2), ("q1", 1, 3), ("q2", 1, 4), ("s1", 0, 0), ("s2", 0, 3)]
        );
        // The same tree on its side: the column of the upper level steps down past the columns of the lower one.
        let side = strict_flows(&[
            ("top", "column", &["s1", "s2"]),
            ("s1_under", "row", &["s1", "p1"]),
            ("s1_line", "column", &["p1", "p2", "p3"]),
            ("s2_under", "row", &["s2", "q1"]),
            ("s2_line", "column", &["q1", "q2"]),
        ]);
        let groups = unfold_strict(&side).unwrap();
        let mut cells = cells_of(&groups[0]);
        cells.sort();
        assert_eq!(
            cells,
            vec![("p1", 0, 1), ("p2", 1, 1), ("p3", 2, 1), ("q1", 3, 1), ("q2", 4, 1), ("s1", 0, 0), ("s2", 3, 0)]
        );
    }

    /// A tree that cannot stand: two rows from one item, a row from the middle of a row.
    #[test]
    fn rejects_flows_of_one_kind_from_one_line() {
        let twice = unfold_strict(&strict_flows(&[("one", "row", &["a", "b"]), ("two", "row", &["a", "c"])]))
            .unwrap_err();
        assert!(twice.contains("two row flows start from item a"), "{twice}");
        let middle = unfold_strict(&strict_flows(&[("line", "row", &["a", "b", "c"]), ("branch", "row", &["b", "d"])]))
            .unwrap_err();
        assert!(middle.contains("starts from item b in the middle of another row flow"), "{middle}");
        // A row that continues another one from its last item stands tight.
        let chain = unfold_strict(&strict_flows(&[("line", "row", &["a", "b"]), ("more", "row", &["b", "c"])])).unwrap();
        assert_eq!(cells_of(&chain[0]), vec![("a", 0, 0), ("b", 0, 1), ("c", 0, 2)]);
    }

    /// The sides of a strict fan by the place of its node: on the line, before it, past it.
    #[test]
    fn strict_fan_sides_by_the_place_of_the_node() {
        use crate::spec::tests::spec_from_json;
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"head","name":"H"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"out","name":"O"}],
               "relations":[{"from":"head","to":"a"},{"from":"head","to":"b"},{"from":"out","to":"a"},{"from":"b","to":"out"}],
               "flows":[{"id":"list","kind":"column","items":["head","a","b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.strict_fans.len(), 2);
        let mut genes = crate::placement::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        let sides_of = |genes: &Genes, node: &str| {
            let fan = graph.strict_fans.iter().find(|fan| graph.nodes[fan.node].id == node).unwrap();
            strict_fan_sides(&graph, genes, fan)
        };
        // The head of the column: the trunk leaves by the left side and enters the left sides.
        assert_eq!(sides_of(&genes, "head"), (2, 2));
        let column = genes.column[0];
        genes.column[3] = column - 1;
        assert_eq!(sides_of(&genes, "out"), (0, 2));
        genes.column[3] = column + 1;
        assert_eq!(sides_of(&genes, "out"), (2, 0));
        // A relation from an item to the node keeps the same sides, read from its own ends.
        let back = strict_avoided_sides(&graph, &genes, 3).unwrap();
        assert_eq!((back.outgoing, back.incoming), (vec![1, 2, 3], vec![0, 1, 3]));
        // A row: the trunk above it; a node below turns the items down.
        let row = spec_from_json(
            r#"{"nodes":[{"id":"top","name":"T"},{"id":"a","name":"A"},{"id":"b","name":"B"}],
               "relations":[{"from":"top","to":"a"},{"from":"top","to":"b"}],
               "flows":[{"id":"line","kind":"row","items":["a","b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&row).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        let line = genes.row[1];
        for (place, sides) in [(line - 1, (1, 3)), (line, (3, 3)), (line + 1, (3, 1))] {
            genes.row[0] = place;
            assert_eq!(strict_fan_sides(&graph, &genes, &graph.strict_fans[0]), sides);
        }
    }

    #[test]
    fn rejects_cycle_of_strict_flows() {
        let error = unfold_strict(&strict_flows(&[("there", "row", &["a", "b", "c"]), ("back", "row", &["c", "a"])]))
            .unwrap_err();
        assert!(error.contains("form a cycle: flow back, item a"), "{error}");
    }

    /// Spec check: the unfolding errors and the limits of strict flows reach the spec error.
    #[test]
    fn spec_rejects_bad_strict_flows() {
        use crate::spec::{DiagramSpec, validate_spec};
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        let error_of = |rest: &str| {
            let spec: DiagramSpec = serde_json::from_str(&format!("{{{nodes},{rest}}}")).unwrap();
            validate_spec(&spec).unwrap_err()
        };
        let cycle = error_of(r#""flows":[{"id":"x","kind":"row","items":["a","b"]},{"id":"y","kind":"row","items":["b","a"]}]"#);
        assert!(cycle.contains("cycle"), "{cycle}");
        let container = error_of(
            r#""containers":[{"id":"box","contains":["a"]}],"flows":[{"id":"x","kind":"column","items":["box","b"]}]"#,
        );
        assert!(container.contains("not supported yet"), "{container}");
        let across = error_of(
            r#""containers":[{"id":"box","contains":["a"]}],"flows":[{"id":"x","kind":"column","items":["a","b"]}]"#,
        );
        assert!(across.contains("different containers"), "{across}");
    }

    /// A tall node is a flow item of every row it covers: the order, the gap and the strict line read its span.
    #[test]
    fn tall_item_takes_its_rows() {
        use crate::spec::tests::spec_from_json;
        let graph_of = |kind: &str| {
            let spec = spec_from_json(&format!(
                r#"{{"nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B"}}],
                    "flows":[{{"id":"f","kind":"{kind}","items":["a","b"]}}]}}"#
            ));
            // a covers three rows.
            DiagramGraph::with_spans(&spec, &[3, 1]).unwrap()
        };
        let placed = vec![true; 4];
        let at = |graph: &DiagramGraph, b: (i32, i32)| {
            let mut genes = crate::placement::initial_placement(graph, 1, &crate::settings::Settings::for_tests().placement);
            (genes.row[0], genes.column[0], genes.row[1], genes.column[1]) = (0, 0, b.0, b.1);
            graph.restore_covered(&mut genes);
            genes
        };
        let down = graph_of("top-to-bottom");
        let genes = at(&down, (1, 1));
        let rect = item_rect(&down, FlowItem::Node(0), &genes, &[], &placed).unwrap();
        assert_eq!((rect.first_row, rect.last_row, rect.first_column, rect.last_column), (0, 2, 0, 0));
        let valid = |graph: &DiagramGraph, b: (i32, i32)| flows_valid_among(graph, &at(graph, b), &[], &placed);
        // Beside a covered row b is not below a; under the last covered row it is, with no gap.
        assert!(!valid(&down, (1, 1)) && !valid(&down, (2, 1)) && valid(&down, (3, 1)));
        assert!(gaps(&down, &at(&down, (3, 0))).is_empty());
        assert_eq!(gaps(&down, &at(&down, (4, 1))), vec![(0, 0, 1, 2)]);
        // To the right of any covered row b stands level with a.
        let right = graph_of("left-to-right");
        assert!(gaps(&right, &at(&right, (2, 1))).is_empty());
        assert_eq!(gaps(&right, &at(&right, (3, 1))), vec![(0, 0, 1, 1)]);
        // A strict column steps past the covered rows; a strict row keeps the tops on one line.
        let (column, row) = (graph_of("column"), graph_of("row"));
        assert!(valid(&column, (3, 0)) && !valid(&column, (1, 0)) && !valid(&column, (4, 0)));
        assert!(valid(&row, (0, 1)) && !valid(&row, (1, 1)));
    }

    #[test]
    fn parses_every_kind() {
        for kind in CONCRETE_KINDS.iter().chain(&[FlowKind::Auto, FlowKind::Column, FlowKind::Row]) {
            assert_eq!(FlowKind::parse(kind.name()), Some(*kind));
        }
        assert_eq!(FlowKind::parse("lr"), None);
    }
}
