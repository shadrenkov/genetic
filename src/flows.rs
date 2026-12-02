//! Flows and bindings: the orders the spec sets on nodes and frames (`flows`, the grid).
//!
//! A flow is an ordered chain of nodes and containers. A flow item in slots is a rectangle: a node is one slot, a
//! container is the slots of all its nodes. Order is strict: a placement where an item is out of place relative to the
//! previous one is invalid. Strict flows unfold into rigid groups whose slots the spec fixes. The soft size term pulls
//! the sizes of the containers of a flow together.
//!
//! A binding holds frames in an order along one axis and, with an extent, in shared sizes: the bands of a flow of
//! containers and of a grid. A binding is an ordered list of bands and its members, each a container over a run of
//! bands. Line `k` lies between bands `k-1` and `k`: the members that end before it stand on one side, those that
//! start at it on the other, and a member that crosses it has no part in it. Two rules:
//!   order — at every line, the members that start at it stand along the axis after the end of every member that
//!     ends before it and after the start of every member that starts before it: every band keeps a slot;
//!   extent — `None`: order alone, the binding of a flow of containers, a binding of single-frame bands. `Full`: a
//!     member spans from the start of its first band to the end of its last, the bands touch — a band ends on the
//!     slot line before the next one begins — and the first starts and the last ends at the outer lines of all the
//!     frames of the binding; a binding of one band spans them all. The rows and the columns of a grid.
//!
//! The bound rectangles (`bound_rects`) are the only place where a frame grows past the slots of its nodes: a
//! stretched frame takes empty slots, accepts no foreign node, and its ancestors grow with it. Validity, the order
//! repair, the slot layout, compaction, fan blocks and `check` all read them.
//!
//! Repair moves an offending item into the nearest valid band, inserting empty rows or columns; a band of the grid out
//! of order moves with all its nodes.

use crate::genes::{Genes, Laying};
use crate::graph::DiagramGraph;
use crate::hashing::{HashMap, HashSet};
use crate::sizes::SlotRect;
use crate::slots::{Axis, DOWN, LEFT, RIGHT, SIDES, Side, UP, side_axis};
use serde::{Deserialize, Serialize};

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
    /// Strict: every next item stands in the next slot below, in the same column.
    Column,
    /// Strict: every next item stands in the next slot to the right, in the same row.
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
            "left-to-right" | "right-to-left" => FlowKind::LeftToRight,
            "top-to-bottom" | "bottom-to-top" => FlowKind::TopToBottom,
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

    /// Whether the kind written in the spec reads its items backwards: `right-to-left` is `left-to-right` and
    /// `bottom-to-top` is `top-to-bottom` with the items in reverse order. The engine keeps the items in the order of
    /// the kind it parses to, so every rule of that kind holds for them unchanged.
    pub fn reads_backward(text: &str) -> bool {
        matches!(text, "right-to-left" | "bottom-to-top")
    }

    /// A strict kind: the items stand in neighbouring slots of one line, with no choice left to the search.
    pub fn is_strict(self) -> bool {
        matches!(self, FlowKind::Column | FlowKind::Row)
    }
}

/// The direction relations are read in: where "forward" points. Relations outside flows of one axis read left to
/// right; a relation between two items of a flow of one axis reads in the direction the author wrote the flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Frame {
    #[default]
    Right,
    Left,
    Down,
    Up,
}

impl Frame {
    /// The frame of a spec kind: the four kinds of one axis, each in the direction it is written; None — any other.
    pub fn of_kind(text: &str) -> Option<Frame> {
        Some(match text {
            "left-to-right" => Frame::Right,
            "right-to-left" => Frame::Left,
            "top-to-bottom" => Frame::Down,
            "bottom-to-top" => Frame::Up,
            _ => return None,
        })
    }

    /// A step on the screen, `x` to the right and `y` down, as (along, across) in the frame: along — forward,
    /// across — the side a left-to-right reading turns to, down. Down and up turn to the right, the way a column of
    /// text runs on to the next column. In the frame `Right` the step is unchanged.
    pub fn turn<T: std::ops::Neg<Output = T>>(self, x: T, y: T) -> (T, T) {
        match self {
            Frame::Right => (x, y),
            Frame::Left => (-x, y),
            Frame::Down => (y, x),
            Frame::Up => (-y, x),
        }
    }
}

/// Kind names for the error about an unknown kind.
pub const KIND_NAMES: &str =
    "left-to-right, right-to-left, top-to-bottom, bottom-to-top, left-to-right-top-to-bottom, auto, column, row";

/// The items of a spec flow in the order of the kind it parses to: reversed for a kind that reads backwards.
pub fn ordered_items(flow: &crate::spec::SpecFlow) -> Vec<&String> {
    let mut items: Vec<&String> = flow.items.iter().collect();
    if FlowKind::reads_backward(&flow.kind) {
        items.reverse();
    }
    items
}

/// A rigid group: nodes joined by strict flows that share items. The slots of its nodes relative to the top-left
/// corner of the group are fixed by the spec; a layout may only move the group as a whole. A tall node with the
/// slots it covers is a rigid group too: a column of one node.
#[derive(Debug, Clone)]
pub struct RigidGroup {
    pub nodes: Vec<usize>,
    /// Row and column of each node relative to the top-left corner, in the order of `nodes`.
    pub slots: Vec<(i32, i32)>,
    pub height: i32,
    pub width: i32,
}

/// A rigid group unfolded from the spec: item ids with their relative row and column.
#[derive(Debug, Clone, PartialEq)]
pub struct UnfoldedGroup {
    pub slots: Vec<(String, i32, i32)>,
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
    /// The container items as a binding of single-frame bands; None — the kind follows no one axis, or no item is a
    /// container.
    pub binding: Option<Binding>,
    /// Strict flows: the slot of every item along the line, counted from the first item. Items stand in
    /// neighbouring slots unless the flow gives way to what hangs on them. Empty for the other kinds.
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

#[derive(Debug, Clone)]
pub struct RowGap {
    /// The shared item.
    pub shared: FlowItem,
    /// The other items of the pairs, in flow order: items of the cross flow.
    pub row: Vec<FlowItem>,
    /// The gap of the shared item to the rectangle of the row items: empty slots along the axis plus the offset
    /// across it, 0 when the shared item stands next to the row and within its span.
    pub gap: i32,
}

/// The flow kind whose order rule a binding along the axis reads.
fn axis_kind(axis: Axis) -> FlowKind {
    match axis {
        Axis::Down => FlowKind::TopToBottom,
        Axis::Right => FlowKind::LeftToRight,
    }
}

/// The sizes a binding shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// Order alone: every frame keeps the slots of its nodes.
    None,
    /// The bands touch and span the outer lines of the binding along the axis; the frames of a band share its extent:
    /// the rows and the columns of the grid.
    Full,
}

/// A frame of a binding: its container and the run of bands it spans, the first and the last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundMember {
    pub container: usize,
    pub first: usize,
    pub last: usize,
}

/// Frames in an order along an axis: `count` bands in the order of the axis, and the members over them.
#[derive(Clone, PartialEq)]
pub struct Binding {
    pub axis: Axis,
    pub count: usize,
    pub members: Vec<BoundMember>,
    pub extent: Extent,
}

/// The structure hash reads a binding by `Debug`: a binding whose members span one band each is written as the list
/// of its bands, as it always was, so the hashes of such diagrams keep their value.
impl std::fmt::Debug for Binding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut binding = formatter.debug_struct("Binding");
        binding.field("axis", &self.axis);
        if self.members.iter().all(|member| member.first == member.last) {
            let bands: Vec<Vec<usize>> = (0..self.count).map(|band| self.side(band, false).collect()).collect();
            binding.field("bands", &bands);
        } else {
            binding.field("count", &self.count).field("members", &self.members);
        }
        binding.field("extent", &self.extent).finish()
    }
}

impl Binding {
    /// The binding of a flow of containers: one band of one frame per container item, in the order of the flow.
    /// Only `left-to-right` and `top-to-bottom` follow one axis; the binding holds order only.
    /// None — the kind has no axis, or no item is a container.
    pub fn of_flow(kind: FlowKind, items: &[FlowItem]) -> Option<Binding> {
        let axis = match kind {
            FlowKind::LeftToRight => Axis::Right,
            FlowKind::TopToBottom => Axis::Down,
            _ => return None,
        };
        let members: Vec<BoundMember> = items
            .iter()
            .filter_map(|item| match *item {
                FlowItem::Container(container) => Some(container),
                FlowItem::Node(_) => None,
            })
            .enumerate()
            .map(|(band, container)| BoundMember { container, first: band, last: band })
            .collect();
        if members.is_empty() {
            return None;
        }
        Some(Binding { axis, count: members.len(), members, extent: Extent::None })
    }

    /// The containers on one side of line `line`, the outer two too: `end` — of the members that end in band
    /// `line-1`; else of those that start in band `line`.
    pub fn side(&self, line: usize, end: bool) -> impl Iterator<Item = usize> + '_ {
        let at = move |member: &&BoundMember| if end { member.last + 1 == line } else { member.first == line };
        self.members.iter().filter(at).map(|member| member.container)
    }

    /// The lines between the bands, in the order of the axis: line `k`, the containers of the members that end in
    /// band `k-1` and those of the members that start in band `k`.
    pub fn lines(&self) -> impl Iterator<Item = (usize, Vec<usize>, Vec<usize>)> + '_ {
        (1..self.count).map(move |line| (line, self.side(line, true).collect(), self.side(line, false).collect()))
    }
}

/// Slots of an item with everything that hangs on it, relative to the item, and their height and width.
struct Body<'a> {
    slots: Vec<(&'a str, i32, i32)>,
    height: i32,
    width: i32,
}

impl<'a> Body<'a> {
    fn of(slots: Vec<(&'a str, i32, i32)>) -> Body<'a> {
        Body {
            height: slots.iter().map(|slot| slot.1).max().unwrap_or(0) + 1,
            width: slots.iter().map(|slot| slot.2).max().unwrap_or(0) + 1,
            slots,
        }
    }
}

/// Unfolds strict flows into rigid groups.
///
/// Strict flows that share items form one group. Inside a group the parent flow is laid first and the child flows
/// hang on its items. The root is a flow whose first item belongs to no other strict flow; among such flows, or
/// among all when there is none, the one the most other flows start from; then the first in spec order. After the
/// root, again and again, the next flow is the first one in spec order whose first item already has a slot, and
/// only when there is none — the first one with any item placed.
/// The slots do not depend on that order; the order decides the order of the nodes and the flow an error names.
///
/// Every item stands in the next slot of its line. When such slots collide and the flows of the group form a
/// tree, the flows give way to what hangs on their items (`unfold_tree`).
///
/// Errors: a cycle of strict flows, one item with two different slots, two items in one slot, two flows of one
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
    let mut flows_of_item: HashMap<&str, Vec<usize>> = HashMap::default();
    for &(index, _) in &strict {
        for item in &flows[index].items {
            flows_of_item.entry(item.as_str()).or_default().push(index);
        }
    }
    let kind_of_flow: HashMap<usize, FlowKind> = strict.iter().copied().collect();
    let mut done: HashSet<usize> = HashSet::default();
    let mut groups = Vec::new();
    for &(start, _) in &strict {
        if done.contains(&start) {
            continue;
        }
        // Flows of the group: reachable from the start flow over shared items, in spec order.
        let mut members = vec![start];
        let mut seen: HashSet<usize> = HashSet::from_iter([start]);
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
        let slots = match unfold_tight(flows, &members, &kind_of_flow, &flows_of_item) {
            Ok(slots) => slots,
            // The tight slots collide: a tree of flows spreads, anything else is an error.
            Err(error) => match unfold_tree(flows, &members, &kind_of_flow) {
                Some(spread) => spread?,
                None => return Err(error),
            },
        };
        groups.push(UnfoldedGroup { slots });
    }
    Ok(groups)
}

/// Slots of one group with every item in the next slot of its line: the root flow from slot (0, 0), then the
/// flows hanging on placed items. Errors: one item with two different slots, two items in one slot.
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
    // Slot and the flow that gave it, by item; items in the order they were placed.
    let mut slot_of: HashMap<&str, ((i32, i32), usize)> = HashMap::default();
    let mut item_at: HashMap<(i32, i32), (&str, usize)> = HashMap::default();
    let mut order: Vec<&str> = Vec::new();
    let mut pending: Vec<usize> = members.to_vec();
    let mut current = Some(root);
    while let Some(flow) = current {
        pending.retain(|&other| other != flow);
        let items = &flows[flow].items;
        let anchor = items.iter().position(|item| slot_of.contains_key(item.as_str()));
        let (anchor_position, anchor_slot) = match anchor {
            Some(position) => (position as i32, slot_of[items[position].as_str()].0),
            None => (0, (0, 0)),
        };
        for (position, item) in items.iter().enumerate() {
            let step = position as i32 - anchor_position;
            let slot = match kind_of_flow[&flow] {
                FlowKind::Column => (anchor_slot.0 + step, anchor_slot.1),
                _ => (anchor_slot.0, anchor_slot.1 + step),
            };
            if let Some(&(known, other)) = slot_of.get(item.as_str()) {
                if known != slot {
                    return Err(format!(
                        "strict flows {} and {}: item {item} gets two slots, row {} column {} and row {} column {}, relative to {}",
                        flows[other].id, flows[flow].id, known.0, known.1, slot.0, slot.1, flows[root].items[0]
                    ));
                }
                continue;
            }
            if let Some(&(occupant, other)) = item_at.get(&slot) {
                return Err(format!(
                    "strict flows {} and {}: items {occupant} and {item} take one slot",
                    flows[other].id, flows[flow].id
                ));
            }
            slot_of.insert(item.as_str(), (slot, flow));
            item_at.insert(slot, (item.as_str(), flow));
            order.push(item.as_str());
        }
        let placed_first = |flow: &&usize| slot_of.contains_key(flows[**flow].items[0].as_str());
        let placed_any =
            |flow: &&usize| flows[**flow].items.iter().any(|item| slot_of.contains_key(item.as_str()));
        current = pending.iter().find(placed_first).or_else(|| pending.iter().find(placed_any)).copied();
    }
    let top = order.iter().map(|item| slot_of[item].0.0).min().unwrap_or(0);
    let left = order.iter().map(|item| slot_of[item].0.1).min().unwrap_or(0);
    Ok(order
        .iter()
        .map(|item| {
            let (row, column) = slot_of[item].0;
            (item.to_string(), row - top, column - left)
        })
        .collect())
}

/// Slots of one group whose flows form a tree: every flow starts from an item of another one, and no item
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
    let mut line_of: HashMap<&str, usize> = HashMap::default();
    let mut starts: HashMap<&str, Vec<usize>> = HashMap::default();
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
    // The items of a flow after its first one, each with its body, the first of them `lead` slots along the line.
    fn line<'a>(
        flows: &'a [crate::spec::SpecFlow],
        kind_of_flow: &HashMap<usize, FlowKind>,
        starts: &HashMap<&'a str, Vec<usize>>,
        flow: usize,
        lead: i32,
    ) -> Vec<(&'a str, i32, i32)> {
        let kind = kind_of_flow[&flow];
        let mut slots = Vec::new();
        let mut position = lead;
        for item in &flows[flow].items[1..] {
            let body = body(flows, kind_of_flow, starts, item.as_str(), Some(kind));
            for &(inner, row, column) in &body.slots {
                slots.push(match kind {
                    FlowKind::Column => (inner, row + position, column),
                    _ => (inner, row, column + position),
                });
            }
            position += if kind == FlowKind::Column { body.height } else { body.width };
        }
        slots
    }
    // An item with the row and the column that start from it. One of the two hangs on the item, in the next
    // slot; the other is the level of the item and gives way to the rectangle of the hanging one. The flow that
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
        let mut slots = vec![(item, 0, 0)];
        for (index, &flow) in hanging.iter().enumerate() {
            let taken = Body::of(slots.clone());
            let lead = match kind_of_flow[&flow] {
                _ if index == 0 => 1,
                FlowKind::Column => taken.height,
                _ => taken.width,
            };
            slots.extend(line(flows, kind_of_flow, starts, flow, lead));
        }
        Body::of(slots)
    }
    let group = body(flows, kind_of_flow, &starts, root, None);
    Some(Ok(group.slots.iter().map(|&(item, row, column)| (item.to_string(), row, column)).collect()))
}

/// A cycle of strict flows: following the rows to the right, or the columns down, comes back to the same item.
fn strict_cycle(flows: &[crate::spec::SpecFlow], strict: &[(usize, FlowKind)]) -> Result<(), String> {
    for axis in [FlowKind::Row, FlowKind::Column] {
        let mut next: HashMap<&str, Vec<(&str, usize)>> = HashMap::default();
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
        let mut state: HashMap<&str, u8> = HashMap::default();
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

/// The sides a strict fan keeps, by the slots of the layout: the side of the node and the one side of every item.
///
/// The trunk runs along the line of the flow: to the left of a column, above a row. A node on the line itself —
/// in the column of a column, in the row of a row — leaves by the side of the trunk. A node off the line faces
/// it, and the items turn to the node when it stands past the line: to the right of a column, below a row.
pub fn strict_fan_sides(graph: &DiagramGraph, genes: &Genes, fan: &StrictFan) -> (Side, Side) {
    let flow = &graph.flows[fan.flow];
    let FlowItem::Node(first) = flow.items[0] else {
        unreachable!("a strict flow takes nodes");
    };
    let (before, after, node, line) = match flow.kind {
        FlowKind::Column => (LEFT, RIGHT, genes.column[fan.node], genes.column[first]),
        _ => (UP, DOWN, genes.row[fan.node], genes.row[first]),
    };
    match node.cmp(&line) {
        std::cmp::Ordering::Equal => (before, before),
        std::cmp::Ordering::Less => (after, before),
        std::cmp::Ordering::Greater => (before, after),
    }
}

/// Room the trunks of the strict fans need: corridor index → rails, between columns and between rows.
/// The trunk runs in the corridor the items face, past the straight pieces of their ports and of the ports across
/// the corridor, so the corridor holds both pieces and a rail between them. A branch that must hold the own label of
/// its relation (`branch_rooms`) takes the place of the straight piece at the items.
pub fn strict_trunk_needs(
    graph: &DiagramGraph,
    genes: &Genes,
    port_straight: i32,
    branch_rooms: &[[i32; 2]],
) -> [HashMap<i32, i32>; 2] {
    let mut needs = [HashMap::default(), HashMap::default()];
    for fan in &graph.strict_fans {
        let (_, item_side) = strict_fan_sides(graph, genes, fan);
        let FlowItem::Node(first) = graph.flows[fan.flow].items[0] else {
            continue;
        };
        let corridor = match item_side {
            RIGHT => genes.column[first] + 1,
            LEFT => genes.column[first],
            DOWN => genes.row[first] + 1,
            _ => genes.row[first],
        };
        let branch = fan
            .edges
            .iter()
            .filter_map(|&edge| branch_rooms.get(edge))
            .flatten()
            .copied()
            .fold(port_straight, i32::max);
        needs[side_axis(item_side) as usize].insert(corridor, branch + port_straight + 1);
    }
    needs
}

/// The length each relation of a strict fan needs at its item end for its own label, in rails — [at the source, at
/// the target], 0 where nothing beyond the port's straight piece is needed. The branches into the items of a column
/// run across columns, those of a row across rows. Empty without a strict fan.
pub fn strict_branch_rooms(graph: &DiagramGraph, sizes: &crate::sizes::RailSizes, settings: &crate::settings::Settings) -> Vec<[i32; 2]> {
    if graph.strict_fans.is_empty() {
        return Vec::new();
    }
    let mut rooms = vec![[0; 2]; graph.edges.len()];
    for fan in &graph.strict_fans {
        let horizontal = graph.flows[fan.flow].kind == FlowKind::Column;
        // Every branch of the fan takes the longest one: the trunk stays one line, at one distance from the items.
        let longest = fan
            .edges
            .iter()
            .filter_map(|&edge| crate::blocks::branch_label_rails(graph, edge, horizontal, sizes, settings))
            .max()
            .unwrap_or(0);
        if longest <= sizes.port_straight {
            continue;
        }
        for &edge in &fan.edges {
            let at_target = graph.edges[edge].source == fan.node;
            rooms[edge][at_target as usize] = longest;
        }
    }
    rooms
}

/// The sides a relation of a strict fan leaves and enters by — at its source, at its target; None — no strict fan.
pub fn strict_end_sides(graph: &DiagramGraph, genes: &Genes, edge: usize) -> Option<[Side; 2]> {
    let fan = &graph.strict_fans[graph.strict_fan_of_edge[edge]?];
    let (node_side, item_side) = strict_fan_sides(graph, genes, fan);
    Some(if graph.edges[edge].source == fan.node { [node_side, item_side] } else { [item_side, node_side] })
}

/// `strict_end_sides` of every relation; empty — no strict fan.
pub fn strict_sides(graph: &DiagramGraph, genes: &Genes) -> Vec<Option<[Side; 2]>> {
    if graph.strict_fans.is_empty() {
        return Vec::new();
    }
    (0..graph.edges.len()).map(|edge| strict_end_sides(graph, genes, edge)).collect()
}

/// The sides a relation of a strict fan must not take: every side but the fan's one, at each end.
pub fn strict_avoided_sides(graph: &DiagramGraph, genes: &Genes, edge: usize) -> Option<crate::genes::AvoidedSides> {
    let [source_side, target_side] = strict_end_sides(graph, genes, edge)?;
    Some(crate::genes::AvoidedSides {
        outgoing: (0..SIDES).filter(|&side| side != source_side).collect(),
        incoming: (0..SIDES).filter(|&side| side != target_side).collect(),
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

/// The bounding rectangle of the slots of the nodes; None — no node.
pub(crate) fn bounding(nodes: impl Iterator<Item = usize>, row: &[i32], column: &[i32]) -> Option<SlotRect> {
    let mut rect: Option<SlotRect> = None;
    for node in nodes {
        let r = rect.get_or_insert(SlotRect {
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

/// Slots of a flow item: the rectangle of a container, the slot of a node with the rows it covers under it.
fn item_rect(
    graph: &DiagramGraph,
    item: FlowItem,
    genes: &Genes,
    rects: &[Option<SlotRect>],
    placed: &[bool],
) -> Option<SlotRect> {
    match item {
        FlowItem::Node(node) => placed[node].then(|| SlotRect {
            first_row: genes.row[node],
            last_row: genes.row[node] + graph.span_of(node) - 1,
            first_column: genes.column[node],
            last_column: genes.column[node],
        }),
        FlowItem::Container(container) => rects[container],
    }
}

/// Whether b stands in its place after a.
fn follows(kind: FlowKind, a: &SlotRect, b: &SlotRect) -> bool {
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

/// Whether b stands `steps` slots after a on the line of a strict flow: same column and `steps` rows below for
/// `column`, same row and `steps` columns to the right for `row`. The items of a strict flow are nodes, and the
/// steps run between their first slots: a tall item keeps its place by its top slot, the rows it covers are in
/// the steps to the next item.
fn follows_strictly(kind: FlowKind, a: &SlotRect, b: &SlotRect, steps: i32) -> bool {
    match kind {
        FlowKind::Column => a.first_column == b.first_column && b.first_row == a.first_row + steps,
        _ => a.first_row == b.first_row && b.first_column == a.first_column + steps,
    }
}

/// The order of all flows holds for placed nodes. Unplaced items are skipped.
pub fn flows_valid_among(
    graph: &DiagramGraph,
    genes: &Genes,
    rects: &[Option<SlotRect>],
    placed: &[bool],
) -> bool {
    first_flow_violation(graph, genes, rects, placed).is_none()
}

/// The first violation: the flow and the index of the item that is out of place.
fn first_flow_violation(
    graph: &DiagramGraph,
    genes: &Genes,
    rects: &[Option<SlotRect>],
    placed: &[bool],
) -> Option<(usize, usize, usize)> {
    for (index, flow) in graph.flows.iter().enumerate() {
        let kind = kind_of(graph, genes, index);
        let mut previous: Option<(usize, SlotRect)> = None;
        for (position, &item) in flow.items.iter().enumerate() {
            let Some(rect) = item_rect(graph, item, genes, rects, placed) else {
                continue;
            };
            // A strict flow counts the slots between placed items: the unplaced ones in between keep their slots.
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

/// Every binding of the diagram: those of its flows of containers, then the rows and the columns of its grid.
pub fn bindings(graph: &DiagramGraph) -> impl Iterator<Item = &Binding> {
    graph.flows.iter().filter_map(|flow| flow.binding.as_ref()).chain(&graph.grid_bindings)
}

/// The nodes of the given frames of a binding, the covered slots of tall nodes among them.
fn band_nodes<'a>(graph: &'a DiagramGraph, frames: &'a [usize]) -> impl Iterator<Item = usize> + 'a {
    frames.iter().flat_map(|&container| graph.containers[container].all_nodes.iter().copied())
}

/// Container rectangles of the placed nodes after the bindings: the bounding box of every container, then each
/// binding's extent in turn, then the ancestors grown by union, inner containers first. None — no node of the
/// container is placed.
pub fn bound_rects(graph: &DiagramGraph, genes: &Genes, placed: &[bool]) -> Vec<Option<SlotRect>> {
    let (row, column) = (&genes.row, &genes.column);
    let mut rects: Vec<Option<SlotRect>> = graph
        .containers
        .iter()
        .map(|container| {
            bounding(container.all_nodes.iter().copied().filter(|&node| placed[node]), row, column)
        })
        .collect();
    let mut stretched = false;
    for binding in bindings(graph) {
        stretched |= stretch(binding, &mut rects);
    }
    if stretched {
        // Ancestors enclose stretched descendants: inner containers first.
        let mut order: Vec<usize> = (0..graph.containers.len()).collect();
        order.sort_by_key(|&container| graph.containers[container].nesting_height);
        for container in order {
            if let (Some(parent), Some(rect)) = (graph.containers[container].parent, rects[container]) {
                rects[parent] = Some(match rects[parent] {
                    Some(parent_rect) => parent_rect.union(rect),
                    None => rect,
                });
            }
        }
    }
    rects
}

/// The bound rectangles of all containers, every node placed. A container holds the slots its tall nodes cover, so
/// its rectangle reaches the last of them.
pub fn all_bound_rects(graph: &DiagramGraph, genes: &Genes) -> Vec<SlotRect> {
    bound_rects(graph, genes, &vec![true; graph.nodes.len()])
        .into_iter()
        .map(|rect| rect.expect("container is not empty"))
        .collect()
}

/// The first line out of order: the placed frames that start at it do not all stand, read along the axis, after the
/// end of every placed frame that ends before it and after the start of every placed frame that starts before it.
/// A frame that crosses the line counts by its start, so the band before the line keeps a slot. Frames not placed
/// are skipped.
pub fn first_violation(binding: &Binding, rects: &[Option<SlotRect>]) -> Option<usize> {
    let span = |container: usize| rects[container].map(|rect| rect.span(binding.axis));
    let mut end = None;
    for line in 1..binding.count {
        // The ends of the frames that end before the line, the starts of those that start in the band before it.
        let reached = binding.members.iter().filter_map(|member| match span(member.container)? {
            (_, end) if member.last + 1 == line => Some(end),
            (start, _) if member.first + 1 == line => Some(start),
            _ => None,
        });
        end = end.max(reached.max());
        if let (Some(end), Some(start)) = (end, binding.side(line, false).filter_map(span).map(|span| span.0).min())
            && start <= end
        {
            return Some(line);
        }
    }
    None
}

/// Whether the bound rectangles keep the binding's extent: `Full` — at every line, the outer two too, the frames
/// that end before it share their end along the axis, those that start at it share their start, and the one ends on
/// the line before the other begins.
pub fn extent_holds(binding: &Binding, rects: &[SlotRect]) -> bool {
    let span = |container: usize| rects[container].span(binding.axis);
    match binding.extent {
        Extent::None => true,
        Extent::Full => (0..=binding.count).all(|line| {
            let end = shared_value(binding.side(line, true).map(|container| span(container).1));
            let start = shared_value(binding.side(line, false).map(|container| span(container).0));
            match (end, start) {
                (Some(end), Some(start)) => end.zip(start).is_none_or(|(end, start)| end + 1 == start),
                _ => false,
            }
        }),
    }
}

/// The one value of all the given values: Some(None) — there is none; None — they differ.
fn shared_value(mut values: impl Iterator<Item = i32>) -> Option<Option<i32>> {
    let Some(first) = values.next() else { return Some(None) };
    values.all(|other| other == first).then_some(Some(first))
}

/// Applies the binding's extent to the rectangles of its placed frames. Returns whether a rectangle took the extent:
/// the ancestors then grow.
fn stretch(binding: &Binding, rects: &mut [Option<SlotRect>]) -> bool {
    let axis = binding.axis;
    match binding.extent {
        Extent::None => false,
        Extent::Full => {
            // By band: the first line its placed frames start on, the last they end on, and whether one covers it; a
            // band no placed frame covers is no band.
            let placed: Vec<BoundMember> = binding.members.iter().copied().filter(|member| rects[member.container].is_some()).collect();
            let (mut starts, mut ends, mut covered) = (vec![None; binding.count], vec![None; binding.count], vec![false; binding.count]);
            for member in &placed {
                let (start, end) = rects[member.container].expect("placed").span(axis);
                starts[member.first] = Some(starts[member.first].map_or(start, |least: i32| least.min(start)));
                ends[member.last] = ends[member.last].max(Some(end));
                covered[member.first..=member.last].fill(true);
            }
            let (Some(outer_first), Some(outer_last)) = (starts.iter().flatten().min().copied(), ends.iter().flatten().max().copied()) else {
                return false;
            };
            let first_band = covered.iter().position(|&covered| covered);
            for member in &placed {
                let start = if Some(member.first) == first_band { outer_first } else { starts[member.first].expect("a start") };
                // A band ends on the line before the next one begins, never short of its own frames; a band that no
                // frame starts in begins right after them.
                let own = ends[member.last].expect("an end");
                let end = match (member.last + 1..binding.count).find(|&band| covered[band]) {
                    Some(next) => starts[next].map_or(own, |next| own.max(next - 1)),
                    None => outer_last,
                };
                rects[member.container].as_mut().expect("placed").set_span(axis, (start, end));
            }
            true
        }
    }
}

/// The neighbouring containers of every flow: the flow, and each of the two containers with its slot rectangle.
fn container_pairs(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, [(usize, SlotRect); 2])> {
    let rect = |container: usize| (container, crate::sizes::container_slot_rect(graph, container, &genes.row, &genes.column));
    let mut out = Vec::new();
    for (index, flow) in graph.flows.iter().enumerate() {
        let containers: Vec<usize> = flow
            .items
            .iter()
            .filter_map(|item| match *item {
                FlowItem::Container(container) => Some(container),
                FlowItem::Node(_) => None,
            })
            .collect();
        out.extend(containers.windows(2).map(|pair| (index, [rect(pair[0]), rect(pair[1])])));
    }
    out
}

/// Size difference of neighbouring flow containers, in slots: left to right — height, top to bottom — width, other
/// kinds — both. Returns container pairs and the difference.
pub fn size_mismatches(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    for (flow, [(first, a), (second, b)]) in container_pairs(graph, genes) {
        let height = ((a.last_row - a.first_row) - (b.last_row - b.first_row)).abs();
        let width = ((a.last_column - a.first_column) - (b.last_column - b.first_column)).abs();
        let difference = match kind_of(graph, genes, flow) {
            FlowKind::LeftToRight => height,
            FlowKind::TopToBottom => width,
            _ => height + width,
        };
        if difference > 0 {
            out.push((first, second, difference));
        }
    }
    out
}

/// Neighbouring flow containers that do not start on one line: side by side — their top rows differ, one below the
/// other — their left columns differ. A flow of sections reads along one line. Returns the container pairs.
pub fn line_mismatches(graph: &DiagramGraph, genes: &Genes) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (_, [(first, a), (second, b)]) in container_pairs(graph, genes) {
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
            out.push((first, second));
        }
    }
    out
}

/// Distance between slot spans: 0 — the spans overlap, otherwise the number of steps from one to the other.
fn span_distance(a_first: i32, a_last: i32, b_first: i32, b_last: i32) -> i32 {
    (b_first - a_last).max(a_first - b_last).max(0)
}

/// Gap of b after a in slots: empty slots between them along the flow axis plus the offset across it.
/// Adjacent and on one line — 0.
pub fn gap(kind: FlowKind, a: &SlotRect, b: &SlotRect) -> i32 {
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

/// One wish of several neighbouring pairs of soft flows of one axis that share one item, the same end of each pair,
/// while their other items are items of one soft flow of the cross axis — a row under a column wish, a column beside

/// The cross axis of a soft kind of one axis; None — a kind of no one axis.
fn cross_axis(kind: FlowKind) -> Option<FlowKind> {
    match kind {
        FlowKind::LeftToRight => Some(FlowKind::TopToBottom),
        FlowKind::TopToBottom => Some(FlowKind::LeftToRight),
        _ => None,
    }
}

/// The neighbouring pairs of soft flows that read as one wish over a row (`RowGap`): the pairs grouped, each as
/// (flow, index of its first item). A group holds two or more pairs of one kind with one shared item at one end and
/// distinct other items, all of them items of one soft flow of the cross axis that does not hold the shared item.
/// Pairs sharing their first item are grouped before pairs sharing their second, rows in flow order; a pair joins one
/// group at most.
fn row_groups(graph: &DiagramGraph, kinds: &[FlowKind]) -> Vec<(FlowItem, usize, Vec<(usize, usize)>)> {
    let mut pairs: Vec<(usize, usize, FlowKind)> = Vec::new();
    for (index, flow) in graph.flows.iter().enumerate() {
        if cross_axis(kinds[index]).is_some() {
            pairs.extend((0..flow.items.len().saturating_sub(1)).map(|position| (index, position, kinds[index])));
        }
    }
    let mut grouped = vec![false; pairs.len()];
    let mut groups = Vec::new();
    // `end` 0: the pairs share their first item, the row is their second; 1 — the other way round.
    for end in 0..2 {
        for (seed, &(flow, position, kind)) in pairs.iter().enumerate() {
            if grouped[seed] {
                continue;
            }
            let item = |flow: usize, position: usize, end: usize| graph.flows[flow].items[position + end];
            let shared = item(flow, position, end);
            let cross = cross_axis(kind).expect("a pair of one axis");
            for (row_flow, row) in graph.flows.iter().enumerate() {
                if row_flow == flow || kinds[row_flow] != cross || row.items.contains(&shared) {
                    continue;
                }
                let members: Vec<usize> = (0..pairs.len())
                    .filter(|&other| {
                        let (other_flow, other_position, other_kind) = pairs[other];
                        !grouped[other]
                            && other_kind == kind
                            && other_flow != row_flow
                            && item(other_flow, other_position, end) == shared
                            && row.items.contains(&item(other_flow, other_position, 1 - end))
                    })
                    .collect();
                let mut others: Vec<FlowItem> =
                    members.iter().map(|&other| item(pairs[other].0, pairs[other].1, 1 - end)).collect();
                others.sort_by_key(|other| row.items.iter().position(|item| item == other));
                others.dedup();
                if others.len() < 2 {
                    continue;
                }
                for &member in &members {
                    grouped[member] = true;
                }
                groups.push((shared, row_flow, members.iter().map(|&member| (pairs[member].0, pairs[member].1)).collect()));
            }
        }
    }
    groups
}

/// Gaps between neighbouring flow items: flow, indexes of items a and b, gap in slots. The pairs that read as one wish
/// over a row (`row_groups`) are left out of the list and measured as one `RowGap` each.
pub fn gaps(graph: &DiagramGraph, genes: &Genes) -> (Vec<(usize, usize, usize, i32)>, Vec<RowGap>) {
    if graph.flows.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let placed = vec![true; graph.nodes.len()];
    let rects = bound_rects(graph, genes, &placed);
    let rect = |item: FlowItem| item_rect(graph, item, genes, &rects, &placed).expect("item is placed");
    let kinds: Vec<FlowKind> = (0..graph.flows.len()).map(|index| kind_of(graph, genes, index)).collect();
    let mut rows = Vec::new();
    let mut in_row: HashSet<(usize, usize)> = HashSet::default();
    for (shared, row_flow, members) in row_groups(graph, &kinds) {
        let row: Vec<FlowItem> = graph.flows[row_flow]
            .items
            .iter()
            .copied()
            .filter(|row_item| {
                members.iter().any(|&(flow, position)| graph.flows[flow].items[position..=position + 1].contains(row_item))
            })
            .collect();
        let span = row.iter().map(|&row_item| rect(row_item)).reduce(SlotRect::union);
        let kind = kinds[members[0].0];
        let gap = gap(kind, &rect(shared), &span.expect("a row of two items or more"));
        in_row.extend(members);
        rows.push(RowGap { shared, row, gap });
    }
    let mut out = Vec::new();
    for (index, flow) in graph.flows.iter().enumerate() {
        let kind = kinds[index];
        // A strict flow keeps the slots of its rigid group: the room it leaves for lower flows is not a gap.
        if kind.is_strict() {
            continue;
        }
        for (position, pair) in flow.items.windows(2).enumerate() {
            if in_row.contains(&(index, position)) {
                continue;
            }
            let gap = gap(kind, &rect(pair[0]), &rect(pair[1]));
            if gap > 0 {
                out.push((index, position, position + 1, gap));
            }
        }
    }
    (out, rows)
}

/// Moves item b — its nodes `moved` — as a whole into the band right after a: right — columns after a's last
/// column, down — rows after a's last row. The band is cleared by inserting empty columns or rows;
/// insertion is monotonic and keeps the relations between the other items.
fn move_after(
    graph: &DiagramGraph,
    genes: &mut Genes,
    kind: FlowKind,
    a: &SlotRect,
    mut moved: Vec<usize>,
    axis: Axis,
) {
    // A node of a rigid group takes the whole group along.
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
    let ((first, last), start) = (b.span(axis), a.span(axis).1 + 1);
    for (node, line) in genes.along_mut(axis).iter_mut().enumerate() {
        if !moved_set.contains(&node) && *line >= start {
            *line += last - first + 1;
        }
    }
    // Across the axis: a flow of one axis — unchanged; a sector — not before a.
    let across = axis.other();
    let shift = match kind {
        FlowKind::LeftToRightTopToBottom => (a.span(across).0 - b.span(across).0).max(0),
        _ => 0,
    };
    for &node in &moved {
        genes.along_mut(axis)[node] += start - first;
        genes.along_mut(across)[node] += shift;
    }
}

/// Every rigid group stands in its relative slots: the group may be moved only as a whole.
pub fn rigid_groups_hold(graph: &DiagramGraph, genes: &Genes) -> bool {
    graph.rigid_groups.iter().all(|group| {
        let top = genes.row[group.nodes[0]] - group.slots[0].0;
        let left = genes.column[group.nodes[0]] - group.slots[0].1;
        group
            .nodes
            .iter()
            .zip(&group.slots)
            .all(|(&node, &(row, column))| genes.row[node] == top + row && genes.column[node] == left + column)
    })
}

/// Puts a rigid group back into its relative slots: the first node keeps its slot, the group stands in fresh
/// empty columns inserted at its left edge, so it lands on no other node.
fn snap_group(graph: &DiagramGraph, genes: &mut Genes, group: usize) {
    let group = &graph.rigid_groups[group];
    let first = group.nodes[0];
    let top = genes.row[first] - group.slots[0].0;
    let left = genes.column[first] - group.slots[0].1;
    for node in 0..genes.column.len() {
        if !group.nodes.contains(&node) && genes.column[node] >= left {
            genes.column[node] += group.width;
        }
    }
    for (&node, &(row, column)) in group.nodes.iter().zip(&group.slots) {
        genes.row[node] = top + row;
        genes.column[node] = left + column;
    }
}

/// Repair direction: the one where the item moves less.
fn repair_direction(kind: FlowKind, a: &SlotRect, b: &SlotRect) -> Axis {
    match kind {
        FlowKind::LeftToRight => Axis::Right,
        FlowKind::TopToBottom => Axis::Down,
        _ => {
            let right_cost =
                (a.last_column + 1 - b.first_column).max(0) + (a.first_row - b.first_row).max(0);
            let down_cost = (a.last_row + 1 - b.first_row).max(0)
                + if kind == FlowKind::LeftToRightTopToBottom {
                    (a.first_column - b.first_column).max(0)
                } else {
                    0
                };
            if right_cost <= down_cost { Axis::Right } else { Axis::Down }
        }
    }
}

/// Order repair: out-of-place items are moved one by one into the band after the previous one; then the bands of
/// the grid out of place, each with all its nodes, into the band after the previous one along its axis.
/// Empty rows and columns are removed; this keeps the order. Returns a valid placement or None.
pub fn repair(
    graph: &DiagramGraph,
    genes: &Laying,
    is_valid: impl Fn(&DiagramGraph, &Genes) -> bool,
) -> Option<Laying> {
    if graph.flows.is_empty() && graph.grid_bindings.is_empty() {
        return None;
    }
    let mut child = genes.child();
    let placed = vec![true; graph.nodes.len()];
    let bands: usize = graph.grid_bindings.iter().map(|binding| binding.count).sum();
    let limit = (graph
        .flows
        .iter()
        .map(|flow| flow.items.len())
        .sum::<usize>()
        + bands)
        * 2
        + 2;
    for _ in 0..limit {
        let rects = bound_rects(graph, &child, &placed);
        let Some((flow, previous, position)) = first_flow_violation(graph, &child, &rects, &placed)
        else {
            // The frames of the grid that start at a line out of order go, with all their nodes, right after the
            // frames that end before it and after the start of those that cross it.
            let Some((binding, line)) =
                graph.grid_bindings.iter().find_map(|binding| first_violation(binding, &rects).map(|line| (binding, line)))
            else {
                break;
            };
            let frames = |side: &dyn Fn(&BoundMember) -> bool| -> Vec<usize> {
                binding.members.iter().filter(|member| side(member)).map(|member| member.container).collect()
            };
            let (earlier, later) = (frames(&|member| member.last < line), binding.side(line, false).collect::<Vec<_>>());
            let crossing = frames(&|member| member.first < line && line <= member.last);
            let axis = binding.axis;
            let nodes = |frames: &[usize]| bounding(band_nodes(graph, frames), &child.row, &child.column);
            let starts = crossing.iter().filter_map(|&frame| nodes(&[frame])).map(|rect| rect.span(axis).0);
            let reach = nodes(&earlier).map(|rect| rect.span(axis).1).into_iter().chain(starts).max().expect("a band holds nodes");
            let mut a = nodes(&[earlier, crossing].concat()).expect("a band holds nodes");
            a.set_span(axis, (a.span(axis).0, reach));
            move_after(graph, &mut child, axis_kind(binding.axis), &a, band_nodes(graph, &later).collect(), binding.axis);
            continue;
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
            item_nodes(graph, items[position]),
            repair_direction(kind, &a, &b),
        );
    }
    child.row = crate::genes::squeeze_empty_lines(&child.row);
    child.column = crate::genes::squeeze_empty_lines(&child.column);
    child.extra_row_rails.clear();
    child.extra_column_rails.clear();
    child.normalize();
    is_valid(graph, &child).then_some(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(first_row: i32, last_row: i32, first_column: i32, last_column: i32) -> SlotRect {
        SlotRect {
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
            })
            .collect()
    }

    fn slots_of(group: &UnfoldedGroup) -> Vec<(&str, i32, i32)> {
        group.slots.iter().map(|(item, row, column)| (item.as_str(), *row, *column)).collect()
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
            let mut slots = slots_of(&groups[0]);
            slots.sort_by_key(|&(_, row, column)| (column, row));
            let mut sorted = expected.clone();
            sorted.sort_by_key(|&(_, row, column)| (column, row));
            assert_eq!(slots, sorted);
            // The parent row is laid first: its items lead the group.
            assert_eq!(&groups[0].slots[0].0, "f1");
            assert_eq!(&groups[0].slots[1].0, "f2");
        }
    }

    /// A row and a column crossing in a shared item, and a square closed by a second row, are valid.
    #[test]
    fn unfolds_cross_and_square() {
        let cross = unfold_strict(&strict_flows(&[("r", "row", &["a", "x", "b"]), ("c", "column", &["t", "x", "d"])]))
            .unwrap();
        assert_eq!(slots_of(&cross[0]), vec![("a", 1, 0), ("x", 1, 1), ("b", 1, 2), ("t", 0, 1), ("d", 2, 1)]);
        let square = unfold_strict(&strict_flows(&[
            ("top", "row", &["a", "b"]),
            ("left", "column", &["a", "c"]),
            ("right", "column", &["b", "d"]),
            ("bottom", "row", &["c", "d"]),
        ]))
        .unwrap();
        assert_eq!(slots_of(&square[0]), vec![("a", 0, 0), ("b", 0, 1), ("c", 1, 0), ("d", 1, 1)]);
        // Flows without shared items are separate groups.
        let apart = unfold_strict(&strict_flows(&[("r", "row", &["a", "b"]), ("c", "column", &["x", "y"])])).unwrap();
        assert_eq!(apart.len(), 2);
    }

    #[test]
    fn strict_flows_name_their_conflicting_items_and_cycles() {
        let cases: &[(&[(&str, &str, &[&str])], &[&str])] = &[
            (&[
                ("top", "row", &["a", "b", "c"]),
                ("left", "column", &["a", "d"]),
                ("bottom", "row", &["d", "e"]),
                ("right", "column", &["c", "e"]),
            ], &["item e gets two slots", "bottom", "right"]),
            (&[
                ("top", "row", &["a", "b"]),
                ("left", "column", &["a", "c"]),
                ("bottom", "row", &["c", "d"]),
                ("right", "column", &["x", "b", "e"]),
            ], &["items e and d take one slot", "bottom", "right"]),
            (&[
                ("there", "row", &["a", "b", "c"]),
                ("back", "row", &["c", "a"]),
            ], &["form a cycle: flow back, item a"]),
        ];
        for (flows, fragments) in cases {
            let error = unfold_strict(&strict_flows(flows)).unwrap_err();
            for fragment in *fragments {
                assert!(error.contains(fragment), "{error}");
            }
        }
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
        let mut slots = slots_of(&groups[0]);
        slots.sort();
        assert_eq!(
            slots,
            vec![("d1", 0, 0), ("d2", 0, 2), ("p1", 2, 0), ("p2", 3, 0), ("q1", 2, 1), ("s1", 1, 0), ("s2", 1, 1), ("s3", 1, 2)]
        );
        assert_eq!(&groups[0].slots[0].0, "d1");
        // The lowest level as rows: every upper row steps past them.
        let rows = strict_flows(&[
            ("top", "row", &["s1", "s2"]),
            ("s1_under", "column", &["s1", "p1"]),
            ("s1_line", "row", &["p1", "p2", "p3"]),
            ("s2_under", "column", &["s2", "q1"]),
            ("s2_line", "row", &["q1", "q2"]),
        ]);
        let groups = unfold_strict(&rows).unwrap();
        let mut slots = slots_of(&groups[0]);
        slots.sort();
        assert_eq!(
            slots,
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
        let mut slots = slots_of(&groups[0]);
        slots.sort();
        assert_eq!(
            slots,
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
        assert_eq!(slots_of(&chain[0]), vec![("a", 0, 0), ("b", 0, 1), ("c", 0, 2)]);
    }

    /// The sides of a strict fan by the place of its node: on the line, before it, past it.
    #[test]
    fn strict_fan_sides_by_the_place_of_the_node() {
        use crate::spec::tests::spec_from_json;
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"head","name":"H"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"out","name":"O"}],
               "relations":[{"from":"head","to":"a"},{"from":"head","to":"b"},{"from":"out","to":"a"},{"from":"out","to":"b"}],
               "flows":[{"id":"list","kind":"column","items":["head","a","b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.strict_fans.len(), 2);
        let mut genes = crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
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
        // A row: the trunk above it; a node below turns the items down.
        let row = spec_from_json(
            r#"{"nodes":[{"id":"top","name":"T"},{"id":"a","name":"A"},{"id":"b","name":"B"}],
               "relations":[{"from":"top","to":"a"},{"from":"top","to":"b"}],
               "flows":[{"id":"line","kind":"row","items":["a","b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&row).unwrap();
        let mut genes = crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        let line = genes.row[1];
        for (place, sides) in [(line - 1, (1, 3)), (line, (3, 3)), (line + 1, (3, 1))] {
            genes.row[0] = place;
            assert_eq!(strict_fan_sides(&graph, &genes, &graph.strict_fans[0]), sides);
        }
    }

    /// Three top-to-bottom flows from one item to the three items of a left-to-right row are one wish: the item over
    /// the row, anywhere within its span.
    #[test]
    fn flows_to_the_items_of_a_row_are_one_wish() {
        use crate::spec::tests::spec_from_json;
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"top","name":"T"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "flows":[{"id":"row","kind":"left-to-right","items":["a","b","c"]},
                        {"id":"to-a","kind":"top-to-bottom","items":["top","a"]},
                        {"id":"to-b","kind":"top-to-bottom","items":["top","b"]},
                        {"id":"to-c","kind":"top-to-bottom","items":["top","c"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let mut genes = crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        for (node, column) in [(1, 0), (2, 1), (3, 2)] {
            (genes.row[node], genes.column[node]) = (1, column);
        }
        for (column, over_row) in [(0, 0), (1, 0), (2, 0), (3, 1)] {
            (genes.row[0], genes.column[0]) = (0, column);
            let (pairs, rows) = gaps(&graph, &genes);
            assert!(pairs.is_empty(), "column {column}: {pairs:?}");
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].shared, FlowItem::Node(0));
            assert_eq!(rows[0].row, vec![FlowItem::Node(1), FlowItem::Node(2), FlowItem::Node(3)]);
            assert_eq!(rows[0].gap, over_row, "column {column}");
        }
    }

    /// A labelled relation of a strict fan asks its branch at the item to hold the label, and the trunk's corridor
    /// widens for it; with no room asked the corridor holds the straight pieces alone.
    #[test]
    fn strict_branch_holds_the_own_label() {
        use crate::spec::tests::spec_from_json;
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"head","name":"H"},{"id":"a","name":"A"},{"id":"b","name":"B"}],
               "relations":[{"from":"head","to":"a","label":"holds the first part"},{"from":"head","to":"b"}],
               "flows":[{"id":"list","kind":"column","items":["head","a","b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let settings = crate::settings::Settings::for_tests();
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::placement::seeding::initial_placement(&graph, 1, &settings.placement);
        let rooms = strict_branch_rooms(&graph, &sizes, &settings);
        // The label stands at the item, the target; the bare relation takes the same branch, so the trunk is one line.
        assert!(rooms[0][1] > sizes.port_straight && rooms[0][0] == 0, "{rooms:?}");
        assert_eq!(rooms[1], rooms[0]);
        let corridor = genes.column[0];
        let [columns, _] = strict_trunk_needs(&graph, &genes, sizes.port_straight, &rooms);
        assert_eq!(columns[&corridor], rooms[0][1] + sizes.port_straight + 1);
        let [columns, _] = strict_trunk_needs(&graph, &genes, sizes.port_straight, &[]);
        assert_eq!(columns[&corridor], 2 * sizes.port_straight + 1);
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
            let mut genes = crate::placement::seeding::initial_placement(graph, 1, &crate::settings::Settings::for_tests().placement);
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
        assert!(gaps(&down, &at(&down, (3, 0))).0.is_empty());
        assert_eq!(gaps(&down, &at(&down, (4, 1))).0, vec![(0, 0, 1, 2)]);
        // To the right of any covered row b stands level with a.
        let right = graph_of("left-to-right");
        assert!(gaps(&right, &at(&right, (2, 1))).0.is_empty());
        assert_eq!(gaps(&right, &at(&right, (3, 1))).0, vec![(0, 0, 1, 1)]);
        // A strict column steps past the covered rows; a strict row keeps the tops on one line.
        let (column, row) = (graph_of("column"), graph_of("row"));
        assert!(valid(&column, (3, 0)) && !valid(&column, (1, 0)) && !valid(&column, (4, 0)));
        assert!(valid(&row, (0, 1)) && !valid(&row, (1, 1)));
    }

    /// A relation between items of a flow of one axis reads in the flow's direction; any other — left to right.
    #[test]
    fn edge_frames_follow_the_flow() {
        use crate::spec::tests::spec_from_json;
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"plan","name":"P"},{"id":"step","name":"S"},{"id":"depot","name":"D"},{"id":"ship","name":"H"},{"id":"log","name":"L"}],
               "relations":[{"from":"plan","to":"step"},{"from":"depot","to":"step"},{"from":"ship","to":"step"},{"from":"step","to":"log"}],
               "flows":[{"id":"c","kind":"top-to-bottom","items":["plan","step"]},
                        {"id":"r","kind":"bottom-to-top","items":["depot","step"]},
                        {"id":"a","kind":"right-to-left","items":["ship","step"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.edge_frame, vec![Frame::Down, Frame::Up, Frame::Left, Frame::Right]);
        // The same order written forward reads the other way: another structure.
        let forward = spec_from_json(
            r#"{"nodes":[{"id":"plan","name":"P"},{"id":"step","name":"S"},{"id":"depot","name":"D"},{"id":"ship","name":"H"},{"id":"log","name":"L"}],
               "relations":[{"from":"plan","to":"step"},{"from":"depot","to":"step"},{"from":"ship","to":"step"},{"from":"step","to":"log"}],
               "flows":[{"id":"c","kind":"top-to-bottom","items":["plan","step"]},
                        {"id":"r","kind":"top-to-bottom","items":["step","depot"]},
                        {"id":"a","kind":"left-to-right","items":["step","ship"]}]}"#,
        );
        let forward = DiagramGraph::from_spec(&forward).unwrap();
        assert_eq!(forward.flows.iter().map(|flow| (flow.kind, flow.items.clone())).collect::<Vec<_>>(),
            graph.flows.iter().map(|flow| (flow.kind, flow.items.clone())).collect::<Vec<_>>());
        assert_ne!(forward.structure_hash(), graph.structure_hash());
        // A step straight along each frame reads forward; the across side turns right for the vertical ones.
        assert_eq!(Frame::Down.turn(0, 1), (1, 0));
        assert_eq!(Frame::Up.turn(0, -1), (1, 0));
        assert_eq!(Frame::Left.turn(-1, 0), (1, 0));
        assert_eq!(Frame::Up.turn(1, -1), (1, 1));
    }

    #[test]
    fn parses_every_kind() {
        for kind in CONCRETE_KINDS.iter().chain(&[FlowKind::Auto, FlowKind::Column, FlowKind::Row]) {
            assert_eq!(FlowKind::parse(kind.name()), Some(*kind));
        }
        assert_eq!(FlowKind::parse("lr"), None);
        assert_eq!(FlowKind::parse("right-to-left"), Some(FlowKind::LeftToRight));
        assert_eq!(FlowKind::parse("bottom-to-top"), Some(FlowKind::TopToBottom));
        assert!(FlowKind::reads_backward("right-to-left") && FlowKind::reads_backward("bottom-to-top"));
        assert!(!FlowKind::reads_backward("left-to-right") && !FlowKind::reads_backward("top-to-bottom"));
    }

    /// A backward kind is its forward kind with the items reversed: the next item stands to the left, or above.
    #[test]
    fn backward_kinds_reverse_the_items() {
        use crate::spec::tests::spec_from_json;
        for (kind, next_at) in [("right-to-left", (0, -1)), ("bottom-to-top", (-1, 0))] {
            let spec = spec_from_json(&format!(
                r#"{{"nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B"}}],
                    "flows":[{{"id":"f","kind":"{kind}","items":["a","b"]}}]}}"#
            ));
            let graph = DiagramGraph::from_spec(&spec).unwrap();
            assert_eq!(graph.flows[0].items, vec![FlowItem::Node(1), FlowItem::Node(0)]);
            let placed = vec![true; 2];
            let mut genes = crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
            let at = |genes: &mut Genes, b: (i32, i32)| {
                (genes.row[0], genes.column[0]) = (1, 1);
                (genes.row[1], genes.column[1]) = (1 + b.0, 1 + b.1);
            };
            at(&mut genes, next_at);
            assert!(flows_valid_among(&graph, &genes, &[], &placed), "{kind}: b after a");
            at(&mut genes, (-next_at.0, -next_at.1));
            assert!(!flows_valid_among(&graph, &genes, &[], &placed), "{kind}: b before a");
        }
    }

    fn spans(rect: &Option<SlotRect>) -> (i32, i32, i32, i32) {
        let rect = rect.expect("placed");
        (rect.first_row, rect.last_row, rect.first_column, rect.last_column)
    }

    /// A binding of the given bands, every member in one band.
    fn banded(axis: Axis, bands: &[&[usize]], extent: Extent) -> Binding {
        let members = bands
            .iter()
            .enumerate()
            .flat_map(|(band, containers)| containers.iter().map(move |&container| BoundMember { container, first: band, last: band }))
            .collect();
        Binding { axis, count: bands.len(), members, extent }
    }

    /// Bands of one frame each, in index order.
    fn single(axis: Axis, count: usize, extent: Extent) -> Binding {
        Binding { axis, count, members: (0..count).map(|band| BoundMember { container: band, first: band, last: band }).collect(), extent }
    }

    /// A band stands after the previous one along the axis; across the axis the bands may overlap.
    #[test]
    fn bands_keep_their_order_along_the_axis() {
        // Down: band 1 under band 0, its columns overlapping.
        let down = single(Axis::Down, 2, Extent::None);
        assert_eq!(first_violation(&down, &[Some(rect(0, 1, 0, 2)), Some(rect(2, 3, 1, 4))]), None);
        assert_eq!(first_violation(&down, &[Some(rect(0, 1, 0, 2)), Some(rect(1, 3, 3, 4))]), Some(1));
        // Right: band 1 right of band 0, its rows overlapping.
        let right = single(Axis::Right, 2, Extent::None);
        assert_eq!(first_violation(&right, &[Some(rect(0, 2, 0, 1)), Some(rect(1, 4, 2, 3))]), None);
        assert_eq!(first_violation(&right, &[Some(rect(0, 2, 0, 1)), Some(rect(3, 4, 1, 3))]), Some(1));
        // A band with no placed frame is skipped: the next one is read against the last placed band.
        let three = single(Axis::Right, 3, Extent::None);
        assert_eq!(first_violation(&three, &[Some(rect(0, 0, 0, 1)), None, Some(rect(0, 0, 2, 2))]), None);
        assert_eq!(first_violation(&three, &[Some(rect(0, 0, 0, 1)), None, Some(rect(0, 0, 1, 2))]), Some(2));
        // A band is read by the bounding rectangle of its frames.
        let wide = banded(Axis::Down, &[&[0, 1], &[2]], Extent::None);
        let rects = [Some(rect(0, 0, 0, 0)), Some(rect(0, 2, 3, 3)), Some(rect(2, 2, 0, 0))];
        assert_eq!(first_violation(&wide, &rects), Some(1));
    }

    /// `Full`: three bands of rows touch, every frame takes its band's rows, the first starts at the outer top and
    /// the last ends at the outer bottom; columns are untouched.
    #[test]
    fn full_extent_makes_bands_touch() {
        let rows = banded(Axis::Down, &[&[0, 1], &[2], &[3, 4]], Extent::Full);
        let mut rects = vec![
            Some(rect(1, 1, 0, 0)),
            Some(rect(0, 2, 2, 3)),
            Some(rect(5, 5, 1, 1)),
            Some(rect(7, 8, 0, 0)),
            Some(rect(8, 9, 3, 3)),
        ];
        assert!(stretch(&rows, &mut rects));
        let all: Vec<_> = rects.iter().map(spans).collect();
        assert_eq!(all, [(0, 4, 0, 0), (0, 4, 2, 3), (5, 6, 1, 1), (7, 9, 0, 0), (7, 9, 3, 3)]);
        let placed: Vec<SlotRect> = rects.iter().map(|rect| rect.expect("placed")).collect();
        assert!(extent_holds(&rows, &placed));
        assert!(!extent_holds(&rows, &[rect(0, 4, 0, 0), rect(0, 4, 2, 3), rect(6, 6, 1, 1), placed[3], placed[4]]));
        // One band spans everything: every frame takes the outer columns of the binding.
        let columns = banded(Axis::Right, &[&[0, 1, 2]], Extent::Full);
        let mut lanes = vec![Some(rect(0, 0, 1, 2)), Some(rect(1, 1, 0, 0)), Some(rect(2, 3, 2, 4))];
        assert!(stretch(&columns, &mut lanes));
        let all: Vec<_> = lanes.iter().map(spans).collect();
        assert_eq!(all, [(0, 0, 0, 4), (1, 1, 0, 4), (2, 3, 0, 4)]);
        // A band with no placed frame is no band: its neighbours touch.
        let mut sparse = vec![Some(rect(0, 0, 0, 0)), None, Some(rect(3, 3, 0, 0))];
        assert!(stretch(&single(Axis::Down, 3, Extent::Full), &mut sparse));
        assert_eq!((spans(&sparse[0]), sparse[1], spans(&sparse[2])), ((0, 2, 0, 0), None, (3, 3, 0, 0)));
    }

    /// A member over bands 0 and 1 of three rows: at the line it crosses it counts by its start alone, it is ordered
    /// against the frames on either side of the line it ends at, and it spans from the start of its first band to the
    /// end of its last.
    #[test]
    fn a_member_spans_its_bands() {
        let mut rows = banded(Axis::Down, &[&[1], &[2], &[3]], Extent::Full);
        rows.members.insert(0, BoundMember { container: 0, first: 0, last: 1 });
        assert_eq!(rows.lines().collect::<Vec<_>>(), [(1, vec![1], vec![2]), (2, vec![0, 2], vec![3])]);
        let at = |rects: &[SlotRect]| -> Vec<Option<SlotRect>> { rects.iter().copied().map(Some).collect() };
        let base = [rect(0, 3, 0, 0), rect(0, 0, 1, 1), rect(2, 2, 1, 1), rect(5, 5, 0, 1)];
        assert_eq!(first_violation(&rows, &at(&base)), None);
        // The third row starts on the last line of the member over two rows; the second row on the line of the first.
        assert_eq!(first_violation(&rows, &at(&[base[0], base[1], base[2], rect(3, 3, 0, 1)])), Some(2));
        assert_eq!(first_violation(&rows, &at(&[base[0], base[1], rect(0, 0, 1, 1), base[3]])), Some(1));
        // The member over two rows counts at the line it crosses by its start: the second row starts below it.
        assert_eq!(first_violation(&rows, &at(&[rect(2, 3, 0, 0), base[1], base[2], base[3]])), Some(1));
        let mut rects = at(&base);
        assert!(stretch(&rows, &mut rects));
        let all: Vec<_> = rects.iter().map(spans).collect();
        assert_eq!(all, [(0, 4, 0, 0), (0, 1, 1, 1), (2, 4, 1, 1), (5, 5, 0, 1)]);
        let placed: Vec<SlotRect> = rects.iter().map(|rect| rect.expect("placed")).collect();
        assert!(extent_holds(&rows, &placed));
        assert!(!extent_holds(&rows, &[placed[0], placed[1], rect(3, 4, 1, 1), placed[3]]));
    }

    /// A stretched frame grows its ancestors; a flow of containers binds order only, and a flow of another kind
    /// binds nothing.
    #[test]
    fn bound_rects_grow_the_ancestors() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
                "containers":[{"id":"outer","contains":["inner"]},{"id":"inner","contains":["a"]},
                              {"id":"tall","contains":["b","c"]}],
                "flows":[{"id":"f","kind":"left-to-right","items":["inner","tall"]}]}"#,
        );
        let mut graph = DiagramGraph::from_spec(&spec).unwrap();
        let mut genes =
            crate::placement::seeding::initial_placement(&graph, 1, &crate::settings::Settings::for_tests().placement);
        (genes.row, genes.column) = (vec![0, 0, 2], vec![0, 1, 1]);
        let index = |id: &str| graph.containers.iter().position(|container| container.id == id).unwrap();
        let (inner, tall) = (index("inner"), index("tall"));
        let flow = graph.flows[0].binding.clone().expect("a flow of containers to the right");
        assert_eq!(flow, banded(Axis::Right, &[&[inner], &[tall]], Extent::None));
        let rects = all_bound_rects(&graph, &genes);
        let at = |rects: &[SlotRect], id: &str| spans(&Some(rects[index(id)]));
        assert_eq!((at(&rects, "inner"), at(&rects, "outer"), at(&rects, "tall")), ((0, 0, 0, 0), (0, 0, 0, 0), (0, 2, 1, 1)));
        // One band of rows holding both frames: each takes the rows of all, and the outer frame grows with the inner.
        graph.grid_bindings = vec![banded(Axis::Down, &[&[inner, tall]], Extent::Full)];
        let rects = all_bound_rects(&graph, &genes);
        assert_eq!((at(&rects, "inner"), at(&rects, "outer"), at(&rects, "tall")), ((0, 2, 0, 0), (0, 2, 0, 0), (0, 2, 1, 1)));
        assert_eq!(Binding::of_flow(FlowKind::LeftToRightTopToBottom, &graph.flows[0].items), None);
    }

}
