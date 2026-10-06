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
    /// To the right in the same rows, or in any row below.
    RowByRow,
    /// The search picks the kind: a flow gene.
    Auto,
    /// Strict: every next item stands in the next cell below, in the same column.
    Column,
    /// Strict: every next item stands in the next cell to the right, in the same row.
    Row,
}

/// Kinds `auto` chooses from.
pub const CONCRETE_KINDS: [FlowKind; 4] = [
    FlowKind::LeftToRight,
    FlowKind::TopToBottom,
    FlowKind::LeftToRightTopToBottom,
    FlowKind::RowByRow,
];

impl FlowKind {
    pub fn parse(text: &str) -> Option<FlowKind> {
        Some(match text {
            "left-to-right" => FlowKind::LeftToRight,
            "top-to-bottom" => FlowKind::TopToBottom,
            "left-to-right-top-to-bottom" => FlowKind::LeftToRightTopToBottom,
            "row-by-row" => FlowKind::RowByRow,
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
            FlowKind::RowByRow => "row-by-row",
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
    "left-to-right, top-to-bottom, left-to-right-top-to-bottom, row-by-row, auto, column, row";

/// A rigid group: nodes joined by strict flows that share items. The cells of its nodes relative to the top-left
/// corner of the group are fixed by the spec; a layout may only move the group as a whole.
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
/// Errors: a cycle of strict flows, one item with two different cells, two items in one cell.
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
        let candidates = if free.is_empty() { &members } else { &free };
        let most = candidates.iter().map(|&flow| children(flow)).max().unwrap_or(0);
        let root = candidates.iter().copied().find(|&flow| children(flow) == most).unwrap_or(members[0]);
        // Cell and the flow that gave it, by item; items in the order they were placed.
        let mut cell_of: HashMap<&str, ((i32, i32), usize)> = HashMap::new();
        let mut item_at: HashMap<(i32, i32), (&str, usize)> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        let mut pending: Vec<usize> = members.clone();
        let mut current = Some(root);
        while let Some(flow) = current {
            pending.retain(|&other| other != flow);
            done.insert(flow);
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
        groups.push(UnfoldedGroup {
            cells: order
                .iter()
                .map(|item| {
                    let (row, column) = cell_of[item].0;
                    (item.to_string(), row - top, column - left)
                })
                .collect(),
        });
    }
    Ok(groups)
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

fn item_rect(
    item: FlowItem,
    genes: &Genes,
    rects: &[Option<CellRect>],
    placed: &[bool],
) -> Option<CellRect> {
    match item {
        FlowItem::Node(node) => placed[node].then(|| CellRect {
            first_row: genes.row[node],
            last_row: genes.row[node],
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
        FlowKind::RowByRow => {
            (right && b.first_row <= a.last_row && a.first_row <= b.last_row) || below
        }
        FlowKind::Auto => right || below,
        FlowKind::Column | FlowKind::Row => follows_strictly(kind, a, b, 1),
    }
}

/// Whether b stands `steps` cells after a on the line of a strict flow: same column and `steps` rows below for
/// `column`, same row and `steps` columns to the right for `row`.
fn follows_strictly(kind: FlowKind, a: &CellRect, b: &CellRect, steps: i32) -> bool {
    let same_rows = a.first_row == b.first_row && a.last_row == b.last_row;
    let same_columns = a.first_column == b.first_column && a.last_column == b.last_column;
    match kind {
        FlowKind::Column => same_columns && b.first_row == a.last_row + steps,
        _ => same_rows && b.first_column == a.last_column + steps,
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
            let Some(rect) = item_rect(item, genes, rects, placed) else {
                continue;
            };
            // A strict flow counts the cells between placed items: the unplaced ones in between keep their cells.
            if let Some((previous_position, previous_rect)) = previous
                && !(if kind.is_strict() {
                    follows_strictly(kind, &previous_rect, &rect, (position - previous_position) as i32)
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

/// Distance between cell spans: 0 — the spans overlap, otherwise the number of steps from one to the other.
fn span_distance(a_first: i32, a_last: i32, b_first: i32, b_last: i32) -> i32 {
    (b_first - a_last).max(a_first - b_last).max(0)
}

/// Gap of b after a in cells: empty cells between them along the flow axis plus the offset across it.
/// Adjacent and on one line — 0. A line break in `row-by-row` counts only empty rows.
pub fn gap(kind: FlowKind, a: &CellRect, b: &CellRect) -> i32 {
    let across_rows = span_distance(a.first_row, a.last_row, b.first_row, b.last_row);
    let across_columns =
        span_distance(a.first_column, a.last_column, b.first_column, b.last_column);
    let horizontal = (across_columns - 1).max(0) + across_rows;
    let vertical = (across_rows - 1).max(0) + across_columns;
    match kind {
        FlowKind::LeftToRight | FlowKind::Row => horizontal,
        FlowKind::TopToBottom | FlowKind::Column => vertical,
        FlowKind::RowByRow if across_rows == 0 => horizontal,
        FlowKind::RowByRow => (across_rows - 1).max(0),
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
        for (position, pair) in flow.items.windows(2).enumerate() {
            let a = item_rect(pair[0], genes, &rects, &placed).expect("item is placed");
            let b = item_rect(pair[1], genes, &rects, &placed).expect("item is placed");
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
            // Row: left to right — unchanged; row by row and sector — not above a.
            let row_shift = match kind {
                FlowKind::RowByRow => a.first_row - b.first_row,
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
        let a = item_rect(items[previous], &child, &rects, &placed).expect("item is placed");
        let b = item_rect(items[position], &child, &rects, &placed).expect("item is placed");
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
        assert!(follows(FlowKind::RowByRow, &a, &right));
        assert!(follows(FlowKind::RowByRow, &a, &below_left));
        assert!(!follows(FlowKind::RowByRow, &a, &right_up));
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
        assert_eq!(gap(FlowKind::RowByRow, &a, &rect(2, 2, 0, 0)), 0);
        assert_eq!(gap(FlowKind::RowByRow, &a, &rect(1, 1, 3, 3)), 1);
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
            ("right", "column", &["b", "e"]),
        ]))
        .unwrap_err();
        assert!(error.contains("items d and e take one cell"), "{error}");
        assert!(error.contains("bottom") && error.contains("right"), "{error}");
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

    #[test]
    fn parses_every_kind() {
        for kind in CONCRETE_KINDS.iter().chain(&[FlowKind::Auto, FlowKind::Column, FlowKind::Row]) {
            assert_eq!(FlowKind::parse(kind.name()), Some(*kind));
        }
        assert_eq!(FlowKind::parse("lr"), None);
    }
}
