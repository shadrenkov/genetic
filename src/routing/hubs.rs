//! Hub routing: the hub graph over the slot layout, the path of a relation over it, the path laid onto rails, and the
//! routing of a relation, a fan trunk and a loose fan as one tree by them.
//!
//! The graph. Vertical bands V0 … V2k: an even band is the corridor before a column, an odd one is the column
//! interior; horizontal bands H0 … H2m likewise for rows. Hub (i, j) is the crossing of Vi and Hj; it is missing only
//! inside a node — in its slots and in the corridors between the rows it covers. An edge is a step between neighbouring
//! hubs along one band. Its capacity is the band rails that span the whole stretch, minus a reserve for turning; the
//! groups of lines on an edge are its usage, and a full edge is closed to other groups (no load cost) — to a band only
//! once the routing may take no rail more: before, a band's path along a full edge widens its corridor (`laid`).
//!
//! The path: Dijkstra over "hub × direction" states, from the hubs on the source node's sides to the hubs on the
//! target node's sides or at a fan spine. Cost is the length between hub centres plus bends weighted by relation
//! importance; port sides cost as in the router.
//!
//! The rails: the path is cut into straight pieces; the first lies on the source port line, the last on the target
//! port line or ends at a fan spine; a middle one picks a rail of its band. A turn point is the crossing of
//! neighbouring pieces' rails, so rails are chosen by dynamic programming over pairs of neighbouring pieces: each
//! segment is checked at once against the router's occupancy rules. There is no search over the crossings.
//!
//! The routing: a path, then its rails; a piece that finds no room closes an edge of the graph and the path is searched
//! again. A child with the same slot layout lays the parent's hub path of a relation the move left alone anew onto
//! rails. A loose fan tries its shapes as one tree and keeps the cheapest by the score. Details — docs/algorithm.md.

use crate::routing::bundles::FanBlockGeometry;
use crate::routing::evaluation::stats;
use crate::genes::{AvoidedPorts, AvoidedSides, CROSS_ENDS, FACING_ENDS, FREE_HUB_SIDE, Laying, NEAREST_FIRST, SEPARATE_LINES};
use crate::graph::{DiagramGraph, FanDirection};
use crate::hashing::{HashMap, HashSet};
use crate::routing::router::{Route, RouteContext, Router, TrunkGoal, polyline_crossings};
use crate::routing::terms::score_routing;
use crate::score::ROUNDING;
use crate::settings::Settings;
use crate::slots::{
    Axis, BLOCKED, DOWN, HORIZONTAL_FRAME_BAND, LEFT, OPPOSITE_SIDE, Port, RIGHT, SIDES, STEP_X, STEP_Y, Side, SlotLayout, UP,
    VERTICAL_FRAME_BAND, side_axis, side_step,
};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// A fan tree laid as its layout was drawn without a shape in the genes: the genes get none.
pub const NO_SHAPE: u8 = u8::MAX;

/// Frames a hub path prices at most: one bit each.
const PRICED_FRAMES_MAX: usize = 64;
/// A step along the own group's lines costs as a step anywhere: outside a fan tree.
const NO_PULL: f64 = 1.0;

/// No more rails per piece are tried: the ones nearest to the band middle.
const MAX_CANDIDATES: usize = 12;
/// "Left edge" rail cost: a share of a rail per step from the side the piece turns to next.
const EDGE_PREFERENCE: f64 = 0.05;
/// The price of a step of a band's piece on the straight piece of another node's free port
/// (`Router::on_free_port_piece`): a rail's step, above the "left edge" preference over a corridor's rails, so a band
/// runs along a node's side off the straight pieces of its free ports wherever its corridor has another rail, and
/// leaves those ports open to the lines laid after it: the want of a rail never blocks a line's right way.
const FREE_PORT_PIECE_PRICE: f64 = 1.0;
/// The price of each rail a member's turn onto its tree's trunk stands nearer the members' side than its trunk offset:
/// above any route's own price, so the offset holds wherever the corridor allows it.
const TRUNK_OFFSET_PRICE: f64 = 1000.0;

/// Band: rails from `from` to `to` inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    pub from: i32,
    pub to: i32,
}

impl Lane {
    pub fn middle(self) -> i32 {
        (self.from + self.to) / 2
    }
}

#[derive(Debug, Clone)]
pub struct HubGraph {
    pub vertical: Vec<Lane>,
    pub horizontal: Vec<Lane>,
    /// Whether hub (i, j) exists: index i + j × number of vertical bands.
    pub exists: Vec<bool>,
    /// Capacity of a step from a hub in a direction: index hub × 4 + direction.
    capacity: Vec<u16>,
    /// Rails of a step outside the outer rectangle of the grid on its free rail with the fewest of them: index as
    /// `capacity`. Empty without a grid.
    outside: Vec<f64>,
    /// Node → hub (i, j) of the interior of its top slot.
    pub node_slots: Vec<(usize, usize)>,
    /// Node → hubs on its sides: right, bottom, left, top.
    side_hubs: Vec<[usize; SIDES]>,
    centers: Vec<(i32, i32)>,
}

impl HubGraph {
    pub fn build(
        slots: &SlotLayout,
        node_width: i32,
        node_height: i32,
        min_run: i32,
        placed: impl Iterator<Item = (usize, usize, usize)>,
    ) -> HubGraph {
        let vertical = lanes(&slots.column_starts, node_width, slots.width as i32);
        let horizontal = lanes(&slots.row_starts, node_height, slots.height as i32);
        let (width, height) = (vertical.len(), horizontal.len());
        let mut exists = vec![true; width * height];
        // A node of `span` rows takes the hubs of its slots and of the corridors between them that its box reaches. Its
        // left and right side hubs stand beside the middle covered row, the upper of two; the bottom one under the last
        // band its box reaches.
        let mut node_slots = Vec::new();
        let mut side_hubs = Vec::new();
        for (node, (column, row, span)) in placed.enumerate() {
            let (i, top) = (2 * column + 1, 2 * row + 1);
            let (middle, last) = (top + (span - 1) / 2 * 2, top + (span - 1) * 2);
            // The bands its box reaches: a tall node drawn shorter than its rows leaves the bands below its box free —
            // a line meets a trunk out of its bottom there, level with a neighbour of that row.
            let reach = slots.node_boxes.get(node).map(|rect| rect.y1);
            let bottom = (top..=last).rev().find(|&j| reach.is_none_or(|y1| f64::from(horizontal[j].from) < y1)).unwrap_or(top).max(middle);
            for j in top..=bottom {
                exists[i + j * width] = false;
            }
            node_slots.push((i, top));
            side_hubs.push([
                i + 1 + middle * width,
                i + (bottom + 1) * width,
                i - 1 + middle * width,
                i + (top - 1) * width,
            ]);
        }
        let mut graph = HubGraph {
            vertical,
            horizontal,
            exists,
            capacity: vec![0; width * height * SIDES],
            outside: Vec::new(),
            node_slots,
            side_hubs,
            centers: Vec::new(),
        };
        graph.centers = (0..width * height)
            .map(|hub| {
                let (i, j) = (hub % width, hub / width);
                (graph.vertical[i].middle(), graph.horizontal[j].middle())
            })
            .collect();
        if slots.grid_outline.is_some() {
            graph.outside = vec![0.0; width * height * SIDES];
        }
        for j in 0..height {
            for i in 0..width {
                for direction in 0..SIDES {
                    if let Some(next) = graph.neighbour(i + j * width, direction) {
                        let (capacity, outside) = graph.lane_capacity(slots, i + j * width, next, min_run);
                        graph.capacity[(i + j * width) * SIDES + direction] = capacity;
                        if let Some(entry) = graph.outside.get_mut((i + j * width) * SIDES + direction) {
                            *entry = outside;
                        }
                    }
                }
            }
        }
        graph
    }

    pub fn width(&self) -> usize {
        self.vertical.len()
    }

    pub fn height(&self) -> usize {
        self.horizontal.len()
    }

    pub fn hub_count(&self) -> usize {
        self.vertical.len() * self.horizontal.len()
    }

    pub fn position(&self, hub: usize) -> (usize, usize) {
        (hub % self.width(), hub / self.width())
    }

    /// Hub centre in rails: middles of its bands.
    pub fn center(&self, hub: usize) -> (i32, i32) {
        self.centers[hub]
    }

    /// Neighbouring hub in a direction, if any.
    pub fn neighbour(&self, hub: usize, direction: Side) -> Option<usize> {
        let (i, j) = self.position(hub);
        let (next_i, next_j) = (i as i32 + STEP_X[direction], j as i32 + STEP_Y[direction]);
        if next_i < 0
            || next_j < 0
            || next_i >= self.vertical.len() as i32
            || next_j >= self.horizontal.len() as i32
        {
            return None;
        }
        let next = next_i as usize + next_j as usize * self.width();
        (self.exists[hub] && self.exists[next]).then_some(next)
    }

    /// Hub on a node side: side 0 is right, 1 bottom, 2 left, 3 top.
    pub fn side_hub(&self, node: usize, side: Side) -> usize {
        self.side_hubs[node][side]
    }

    /// Hub a port's line turns at first: the side hub of its node, or for an extra port on the left or the right — a
    /// port of another covered row of a tall node, or one of a pair about the middle — the hub beside the node on
    /// the port's line.
    pub fn port_hub(&self, port: &Port) -> usize {
        let hub = self.side_hub(port.node, port.side);
        if !port.extra || side_axis(port.side) == Axis::Down {
            return hub;
        }
        let (i, _) = self.position(hub);
        match self.horizontal.iter().position(|lane| lane.from <= port.y && port.y <= lane.to) {
            Some(j) if self.exists[i + j * self.width()] => i + j * self.width(),
            _ => hub,
        }
    }

    /// Band that a step in a direction from a hub runs along: vertical for steps down and up.
    pub fn lane_of_step(&self, hub: usize, direction: Side) -> Lane {
        let (i, j) = self.position(hub);
        if side_axis(direction) == Axis::Down {
            self.vertical[i]
        } else {
            self.horizontal[j]
        }
    }

    /// Rails of a step from a hub in a direction outside the outer rectangle of the grid, on the free rail of its band
    /// with the fewest of them; 0 without a grid.
    pub fn outside_grid(&self, hub: usize, direction: usize) -> f64 {
        self.outside.get(hub * SIDES + direction).copied().unwrap_or(0.0)
    }

    /// Band rails that span the whole stretch between hub centres free of nodes, frame titles and
    /// frame side bands, minus a reserve for turning; and, with a grid, the fewest rails of the stretch outside it
    /// among those free rails.
    fn lane_capacity(&self, slots: &SlotLayout, from: usize, to: usize, min_run: i32) -> (u16, f64) {
        let (from_x, from_y) = self.center(from);
        let (to_x, to_y) = self.center(to);
        let vertical_step = from_x == to_x && self.position(from).0 == self.position(to).0;
        let (lane, span) = if vertical_step {
            (
                self.vertical[self.position(from).0],
                (from_y.min(to_y), from_y.max(to_y)),
            )
        } else {
            (
                self.horizontal[self.position(from).1],
                (from_x.min(to_x), from_x.max(to_x)),
            )
        };
        let band = if vertical_step {
            VERTICAL_FRAME_BAND
        } else {
            HORIZONTAL_FRAME_BAND
        };
        let point = |rail: i32, along: i32| if vertical_step { (rail, along) } else { (along, rail) };
        let (mut free, mut outside) = (0, None::<f64>);
        for rail in lane.from..=lane.to {
            let open = (span.0..=span.1).all(|along| {
                let (x, y) = point(rail, along);
                slots.flags[slots.crossing_at(x, y)] & (BLOCKED | band) == 0
            });
            if !open {
                continue;
            }
            free += 1;
            if slots.grid_outline.is_some() {
                let rails = slots.outside_grid(point(rail, span.0), point(rail, span.1));
                outside = Some(outside.map_or(rails, |fewest| fewest.min(rails)));
            }
        }
        ((free - (min_run - 1)).max(0) as u16, outside.unwrap_or(0.0))
    }
}

/// Hub path: end ports and consecutive hubs with the direction of the step that entered each.
/// The first element is the source-side hub with the port exit direction. A fan trunk has no target port.
#[derive(Debug, Clone, PartialEq)]
pub struct HubPath {
    pub source_port: usize,
    pub target_port: Option<usize>,
    /// Node, side and offset of the ports: they let the path move onto a child's slot layout.
    pub source_key: (usize, usize, i32),
    pub target_key: Option<(usize, usize, i32)>,
    pub steps: Vec<(usize, usize)>,
}

impl HubPath {
    /// The path on a slot layout moved by `shift` bands — columns and rows removed before the slots — from one that was
    /// `from_width` vertical bands wide to one `to_width` × `to_height` bands. None if a step falls off the slot layout.
    fn translated(&self, from_width: usize, to_width: usize, to_height: usize, shift: (i32, i32)) -> Option<HubPath> {
        let steps = self
            .steps
            .iter()
            .map(|&(hub, direction)| {
                let (i, j) = ((hub % from_width) as i32 - shift.0, (hub / from_width) as i32 - shift.1);
                (i >= 0 && j >= 0 && (i as usize) < to_width && (j as usize) < to_height)
                    .then(|| (i as usize + j as usize * to_width, direction))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(HubPath { steps, ..self.clone() })
    }

    /// The parent's path on this graph: ports by keys and open, ends on their sides, all steps present.
    fn rebind(&self, router: &Router, graph: &HubGraph) -> Option<HubPath> {
        let slots = &router.slots;
        let (node, side, offset) = self.source_key;
        let source = slots.port_with_key(node, side, offset)?;
        let target = match self.target_key {
            Some((node, side, offset)) => Some(slots.port_with_key(node, side, offset)?),
            None => None,
        };
        let (first_hub, first_direction) = *self.steps.first()?;
        if first_direction != source.side
            || first_hub != graph.port_hub(source)
            || !router.port_is_open(source.id)
        {
            return None;
        }
        if let Some(target) = target
            && (self.steps.last()?.0 != graph.port_hub(target)
                || !router.port_is_open(target.id))
        {
            return None;
        }
        let steps_exist = self
            .steps
            .windows(2)
            .all(|pair| graph.neighbour(pair[0].0, pair[1].1) == Some(pair[1].0));
        steps_exist.then(|| HubPath {
            source_port: source.id,
            target_port: target.map(|port| port.id),
            ..self.clone()
        })
    }
}

/// Edge occupancy by groups: hub index × 4 + direction → groups.
#[derive(Debug, Clone)]
pub struct HubUsage {
    groups: Vec<Vec<u32>>,
}

impl HubUsage {
    pub fn new(graph: &HubGraph) -> HubUsage {
        HubUsage {
            groups: vec![Vec::new(); graph.hub_count() * SIDES],
        }
    }

    /// An edge is open for a group already on it or while its users are fewer than its capacity.
    fn open_for(
        &self,
        graph: &HubGraph,
        hub: usize,
        direction: usize,
        group: u32,
    ) -> bool {
        let index = hub * SIDES + direction;
        let users = &self.groups[index];
        if users.contains(&group) {
            return true;
        }
        users.len() < graph.capacity[index] as usize
    }

    /// The group holds the edge from a hub in a direction.
    fn holds(&self, hub: usize, direction: usize, group: u32) -> bool {
        self.groups[hub * SIDES + direction].contains(&group)
    }

    /// The edges of a path freed of a group: a fan tree's shape tried and dropped. Exact while no other path of the
    /// group occupied them before.
    fn release(&mut self, path: &HubPath, group: u32) {
        for pair in path.steps.windows(2).filter(|pair| pair[0].0 != pair[1].0) {
            let (from, (to, direction)) = (pair[0].0, pair[1]);
            for (hub, step) in [(from, direction), (to, OPPOSITE_SIDE[direction])] {
                self.groups[hub * SIDES + step].retain(|&user| user != group);
            }
        }
    }

    /// The number of groups on every edge: `occupy` adds a group at the end of an edge's list, so `rollback` to the mark
    /// takes back every path occupied since.
    fn mark(&self) -> Vec<usize> {
        self.groups.iter().map(Vec::len).collect()
    }

    fn rollback(&mut self, mark: &[usize]) {
        self.groups.iter_mut().zip(mark).for_each(|(users, &count)| users.truncate(count));
    }

    /// A path occupies its edges in both directions; a turn in place (`search_hub_path`) holds no edge.
    pub fn occupy(&mut self, path: &HubPath, group: u32) {
        for pair in path.steps.windows(2).filter(|pair| pair[0].0 != pair[1].0) {
            let (from, (to, direction)) = (pair[0].0, pair[1]);
            for (hub, step) in [(from, direction), (to, OPPOSITE_SIDE[direction])] {
                let users = &mut self.groups[hub * SIDES + step];
                if !users.contains(&group) {
                    users.push(group);
                }
            }
        }
    }
}

/// What the routing of single relations reads: the genes, the parent's paths and the relations a move routes anew.
pub struct SingleRouting<'s> {
    pub graph: &'s DiagramGraph,
    pub genes: &'s Laying,
    pub settings: &'s Settings,
    pub hubs: &'s HubGraph,
    pub inherited_paths: Option<&'s Vec<Option<HubPath>>>,
    pub changed: &'s HashSet<usize>,
    pub shifted: bool,
    pub parent_hub_width: usize,
    pub has_parent: bool,
    pub tries: usize,
    pub frame_factor: f64,
}

/// What a hub path is priced by beyond the score's length, bends and ports.
#[derive(Debug, Clone, Copy)]
struct PathPrices {
    /// The only side of a node its ports may take: the shared node of a fan routed as one tree, by the side the tree
    /// tries.
    forced_side: Option<(usize, usize)>,
    /// The share of a step's price on a hub edge the relation's own group already holds: `routing.fan_tree_step`
    /// inside a fan routed as one tree; 1 — no pull.
    own_step: f64,
    /// A step across the border of a frame the relation need not cross pays `frame_crossing` times this
    /// (`routing.hub_frame_factor`); 0 — free.
    frame_factor: f64,
}

/// A relation's pin at the ends a bundle or a strict fan holds: the ports it avoids with the port taken, the sides it
/// avoids, and the far sides facing back that the fallback keeps.
type Pin = (AvoidedPorts, Option<AvoidedSides>, AvoidedSides);

/// A route laid on trial (`SingleRouting::trial`): bends, crossings, the sides of its ends, the way of the piece after
/// each end's first turn, length, whether each end jogs, and the crossings a port it shares with a mate of its bundle
/// forces (`split_crossings`).
type Trial = (usize, usize, [Side; 2], Option<[Side; 2]>, i64, [bool; 2], usize);

/// The port sides and the ports a relation may not take.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Avoided<'a> {
    sides: Option<&'a AvoidedSides>,
    ports: Option<&'a AvoidedPorts>,
    /// Extra ports of a side open to the relation; false — the middle ones alone.
    extra_ports: bool,
}

impl Avoided<'_> {
    const NONE: Avoided<'static> = Avoided { sides: None, ports: None, extra_ports: true };
}

/// Where the path goes: start node with the relation direction, and the target — a node or the hubs at a fan spine.
struct HubRequest<'r> {
    edge: usize,
    start_node: usize,
    outgoing: bool,
    target: HubTarget,
    avoided: Avoided<'r>,
    /// A relation of a strict fan: a port whose straight piece holds only lines of the relation's own group is
    /// open to it — the trunk of the fan may turn where the port of the next item begins.
    own_trunk: bool,
    prices: PathPrices,
}

enum HubTarget {
    Node(usize),
    Hubs(Vec<usize>),
}

/// Path end: target port or fan spine.
#[derive(Clone, Copy)]
enum End<'g> {
    Port,
    Spine(&'g TrunkGoal<'g>),
}

/// Relation route with the price of its rails — length, bends, crossings, as the router prices them —, fan trunk
/// (port and crossings) or an edge (hub, direction) with no room.
enum Realized {
    Route(Route, f64),
    Trunk(usize, Vec<usize>),
    Closed(Option<(usize, usize)>),
}

#[derive(Clone, Copy)]
struct Entry {
    cost: f64,
    state: usize,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost && self.state == other.state
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.state.cmp(&self.state))
    }
}

/// Straight path piece: direction, first hub step and the rails it chooses from.
struct Run {
    direction: usize,
    first_step: Option<(usize, usize)>,
    candidates: Vec<i32>,
    lane: (i32, i32),
}

/// Checked steps and crossings of one piece line by coordinate along it; None inside means forbidden.
struct LineCosts {
    steps: Vec<Option<Option<f64>>>,
    crossings: Vec<Option<Option<f64>>>,
}

/// Spine: vertical or not, its line and span along it.
struct Spine<'g> {
    vertical: bool,
    line: i32,
    span: (i32, i32),
    goal: &'g TrunkGoal<'g>,
}

impl SingleRouting<'_> {
    /// The parent's hub path of a relation the move left alone, on this slot layout. A fan block's trunk, kept at its
    /// first relation, is no line's path.
    fn inherited(&self, router: &Router, edge: usize) -> Option<HubPath> {
        self.inherited_any(router, edge).filter(|path| path.target_key.is_some())
    }

    /// The parent's trunk of a fan block the move left alone — no relation of the fan routed anew, no port of one
    /// traded —, on this slot layout: None when the parent laid the block's relations one by one.
    pub fn inherited_trunk(&self, router: &Router, fan: usize) -> Option<HubPath> {
        let edges = &self.graph.fans[fan].edges;
        if edges.iter().any(|edge| self.changed.contains(edge) || self.genes.moved_ports.iter().any(|moved| moved.0 == *edge)) {
            return None;
        }
        self.inherited_any(router, edges[0]).filter(|path| path.target_key.is_none())
    }

    /// The parent's hub path at a relation: its line's, or its fan block's trunk.
    fn inherited_any(&self, router: &Router, edge: usize) -> Option<HubPath> {
        let (genes, hubs) = (self.genes, self.hubs);
        self.inherited_paths
            .and_then(|paths| paths[edge].as_ref())
            .filter(|_| !self.changed.contains(&edge))
            .and_then(|path| {
                if self.shifted {
                    path.translated(
                        self.parent_hub_width,
                        hubs.width(),
                        hubs.height(),
                        (2 * genes.shift.0, 2 * genes.shift.1),
                    )
                } else {
                    Some(path.clone())
                }
            })
            .map(|mut path| {
                // A port the move traded: the path takes the other port of the side.
                for &(_, from, to) in genes.moved_ports.iter().filter(|moved| moved.0 == edge) {
                    if path.source_key == from {
                        path.source_key = to;
                    } else if path.target_key == Some(from) {
                        path.target_key = Some(to);
                    }
                }
                path
            })
            .and_then(|path| path.rebind(router, hubs))
    }

    /// One relation: the parent's path while the move left it alone, else over hubs, else over hubs with no side
    /// forbidden.
    pub fn route(&self, router: &mut Router, usage: &mut HubUsage, edge: usize) -> Option<HubPath> {
        // A strict fan and an implicit bundle are one block at their node: a member takes the
        // port a member routed before it took there, the first one the side its bundle lies beyond; another only when
        // none of its routes holds it.
        let pin = self.strict_pin(router, edge).or_else(|| self.bundle_pin(router, edge).and_then(|pin| self.bundle_route_pin(router, usage, edge, pin)));
        let pinned = pin.as_ref().map(|(ports, sides, facing)| (ports, sides.as_ref(), facing));
        let stuck_before = router.stuck.borrow().len();
        let path = self.route_pinned(router, usage, edge, pinned).or_else(|| {
            // A band never leaves its fan for a free way while its corridor may take rails: it stays stuck, the
            // evaluation widens the corridor and lays it again.
            (pin.is_some() && !self.held_band_stuck(router, edge, stuck_before)).then(|| self.route_pinned(router, usage, edge, None))?
        })?;
        let path = self.fewest_bends(router, usage, edge, &path).unwrap_or(path);
        Some(self.part_from_mates(router, usage, edge, &path).unwrap_or(path))
    }

    /// Whether a band held by its strict fan or implicit bundle — a band fan, which never parts — got stuck on a
    /// corridor's rails since `stuck_before` while the routing may still take rails (`Router::widen_corridors`): it
    /// stays unrouted rather than leave its fan by a free way, so the corridor takes rails (`routing.line_rails_rounds`)
    /// and the fan is laid whole. A corridor is never full to a band.
    fn held_band_stuck(&self, router: &Router, edge: usize, stuck_before: usize) -> bool {
        router.widen_corridors
            && self.graph.band(edge).is_some()
            && router.stuck.borrow().get(stuck_before..).is_some_and(|stuck| stuck.iter().any(|&(stuck_edge, _, _)| stuck_edge == edge))
    }

    /// A line that shares a port with a mate of its implicit bundle where the shared port forces a crossing
    /// (`split_crossings`) — however it came there: its decision, a path inherited, a pin of a mate laid anew —
    /// is laid again alone, off its mates' ports (`alone_pin`), and keeps the new route where that forces none. A band
    /// keeps its band fan. So is a line or a band whose port, shared with a line of another trunk group, forces
    /// one (`shared_crossings`): laid again off that port. The new path, or None — its route stays as it was.
    fn part_from_mates(&self, router: &mut Router, usage: &mut HubUsage, edge: usize, path: &HubPath) -> Option<HubPath> {
        let graph = self.graph;
        let band = graph.band(edge).is_some();
        let forced = |router: &Router, route: &Route| (if band { 0 } else { split_crossings(graph, router, route) }) + shared_crossings(graph, router, route);
        let route = router.routes[edge].as_ref()?;
        if forced(router, route) == 0 {
            return None;
        }
        let sides = [route.source_side, route.target_side];
        let off_mates = !band && split_crossings(graph, router, route) > 0;
        // The ports it shares with lines of other trunk groups where they force a crossing: it leaves them.
        let shared_ports = (shared_crossings(graph, router, route) > 0).then(|| {
            let group = router.trunk_group(edge);
            [(true, route.source_port), (false, route.target_port)].map(|(at_source, port)| {
                let others = router.routes.iter().flatten().any(|other| {
                    other.edge != edge && router.trunk_group(other.edge) != group && (other.source_port == port || other.target_port == port)
                });
                (at_source, others.then(|| router.slots.ports[port].offset))
            })
        });
        let group = router.trunk_group(edge);
        let (saved, lanes) = (router.routes.clone(), router.lane_snapshot());
        router.release(edge);
        usage.release(path, group);
        let mut pin = self.alone_pin(router, edge, sides, off_mates);
        for (at_source, offset) in shared_ports.into_iter().flatten() {
            let avoided = if at_source { &mut pin.0.source } else { &mut pin.0.target };
            if let Some(offset) = offset
                && !avoided.contains(&offset)
            {
                avoided.push(offset);
            }
        }
        let avoided = Avoided { sides: pin.1.as_ref(), ports: Some(&pin.0), extra_ports: true };
        let prices = PathPrices { forced_side: None, own_step: NO_PULL, frame_factor: self.frame_factor };
        let (mark, usage_mark) = (router.mark(), usage.mark());
        let clean = route_by_hubs(router, self.hubs, usage, edge, avoided, false, self.tries, prices)
            .and_then(|_| router.routes[edge].as_ref().map(|laid| forced(router, laid) == 0))
            .unwrap_or(false);
        router.rollback(mark);
        usage.rollback(&usage_mark);
        router.end_journal();
        if clean && let Some((parted, _)) = route_by_hubs(router, self.hubs, usage, edge, avoided, false, self.tries, prices) {
            return Some(parted);
        }
        router.relay(Vec::new(), &saved, &lanes);
        usage.occupy(path, group);
        None
    }

    /// A route laid and taken back: its bends, crossings, length, and by end the side it takes, the way
    /// its second piece heads, and whether it jogs — its third piece runs the way of its first, so the line could leave
    /// by the side its first turn heads to with a bend fewer.
    fn trial(&self, router: &Router, usage: &HubUsage, edge: usize, avoided: Avoided, prices: PathPrices) -> Option<Trial> {
        self.placed(router, usage, edge, avoided, prices).map(|route| {
            let points = &route.points;
            let way = |from: (i32, i32), to: (i32, i32)| match (to.0.cmp(&from.0), to.1.cmp(&from.1)) {
                (Ordering::Greater, _) => RIGHT,
                (Ordering::Less, _) => LEFT,
                (_, Ordering::Greater) => DOWN,
                _ => UP,
            };
            let count = points.len();
            let turns = (count > 2).then(|| [way(points[1], points[2]), way(points[count - 2], points[count - 3])]);
            let jogs = [
                count > 3 && way(points[0], points[1]) == way(points[2], points[3]),
                count > 3 && way(points[count - 1], points[count - 2]) == way(points[count - 3], points[count - 4]),
            ];
            let length: i64 = points.windows(2).map(|pair| i64::from((pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs())).sum();
            (count.saturating_sub(2), router.crossings_of(&route), [route.source_side, route.target_side], turns, length, jogs, split_crossings(self.graph, router, &route))
        })
    }

    /// The route of a relation as `route_by_hubs` would lay it, placed on the rails but never committed: a trial
    /// measures it and leaves the occupancy, the ports and the routes as they are — nothing to take back.
    fn placed(&self, router: &Router, usage: &HubUsage, edge: usize, avoided: Avoided, prices: PathPrices) -> Option<Route> {
        let data = &router.graph().edges[edge];
        let request = HubRequest { edge, start_node: data.source, outgoing: true, target: HubTarget::Node(data.target), avoided, own_trunk: false, prices };
        match laid(router, self.hubs, usage, &request, End::Port, self.tries)? {
            (_, Realized::Route(route, _)) => Some(route),
            _ => None,
        }
    }

    /// The pin a member of an implicit bundle keeps, within the limit of the rule: the bundle's — its port and
    /// side, its far end facing back —, else the same without the facing, else none, the line alone. Its own route,
    /// laid alone by the slots, is the yardstick: a straight one is never bent for the bundle; a side a rule chooses is taken
    /// only where the route from it costs at most `routing.bundle_extra_bends` bends more and no crossing more, and a far
    /// end facing back never where its first turn heads the way the line's own side already leaves — a side that only
    /// leads into a turn round an obstacle.
    /// Every route is laid and taken back. The decision is kept in `Router::bundle_sides` for the evaluation's later
    /// passes: the sides taken, and whether the line goes alone — on its own best sides, holding no port for its mates.
    fn bundle_route_pin(&self, router: &mut Router, usage: &mut HubUsage, edge: usize, pin: Pin) -> Option<Pin> {
        // A member decided in this evaluation keeps its decision through every later pass.
        let only = |side: Side| (0..SIDES).filter(|&other| other != side).collect::<Vec<Side>>();
        match router.bundle_sides.get(&edge) {
            Some(&(sides, true)) => return Some(self.alone_pin(router, edge, sides, true)),
            Some(&(sides, false)) => return Some((pin.0, Some(AvoidedSides { outgoing: only(sides[0]), incoming: only(sides[1]) }), pin.2)),
            None => {}
        }
        if self.inherited_paths.is_some() && !self.changed.contains(&edge) {
            // A line the move left alone keeps the sides of its parent's path, should that path not lay here: the
            // decision of the parent's laying, with no group port on another side.
            let Some(path) = self.inherited_paths.and_then(|paths| paths[edge].as_ref()).filter(|path| path.target_key.is_some()) else {
                return Some(pin);
            };
            let (mut ports, mut sides) = (pin.0, pin.1.unwrap_or_default());
            sides.outgoing = only(path.source_key.1);
            ports.source_pin = ports.source_pin.filter(|port| port.0 == path.source_key.1);
            if let Some(key) = path.target_key {
                sides.incoming = only(key.1);
                ports.target_pin = ports.target_pin.filter(|port| port.0 == key.1);
            }
            return Some((ports, Some(sides), pin.2));
        }
        let prices = PathPrices { forced_side: None, own_step: NO_PULL, frame_factor: self.frame_factor };
        let genes = self.genes;
        let laid = |router: &mut Router, usage: &mut HubUsage, avoided: Avoided| self.trial(router, usage, edge, avoided, prices);
        // The yardstick is the line's own best free side, by the slots alone — no side or port the search's genes
        // forbid, so the loop never parts a group: its route laid alone, then the route between each other pair of
        // sides that could bend less (`fewest_bends_between`, the fewest first) — or as little, while the best crosses
        // lines; the fewest bends, then the fewest crossings, then the shortest.
        let rank = |laid: &Trial| (laid.0, laid.1, laid.4);
        let mut own = laid(router, usage, Avoided::NONE);
        if let Some(first) = own.filter(|first| first.0 >= 1) {
            let (source, target) = (self.graph.edges[edge].source, self.graph.edges[edge].target);
            let mut pairs = (0..SIDES)
                .flat_map(|from| (0..SIDES).map(move |to| [from, to]))
                .filter(|&pair| pair != first.2)
                .filter_map(|pair| fewest_bends_between(&router.slots, [source, target], pair).map(|bound| (bound, pair)))
                .collect::<Vec<_>>();
            pairs.sort_unstable();
            for (bound, pair) in pairs {
                let best = own.expect("the first route is laid");
                if bound > best.0 || (bound == best.0 && best.1 == 0) {
                    break;
                }
                let only = |side: Side| (0..SIDES).filter(|&other| other != side).collect::<Vec<Side>>();
                let sides = AvoidedSides { outgoing: only(pair[0]), incoming: only(pair[1]) };
                let trial = laid(router, usage, Avoided { sides: Some(&sides), ports: None, extra_ports: true });
                if let Some(trial) = trial.filter(|trial| rank(trial) < rank(&best)) {
                    own = Some(trial);
                }
            }
        }
        let Some((own_bends, own_crossings, own_sides, _, _, _, _)) = own else { return Some(pin) };
        // A bundle of one is no bundle: the line joins only while a mate still may — one that took the bundle's
        // port or joined it, or one not laid yet whose own route is not straight (a straight free line never joins).
        // At the shared node of its declared fan the fan's own rule holds, not the limit of a bundle: the fan never
        // parts there but by direction (a fan block that found no routing as a block lays its members one by one). A
        // fan the layout splits (`split_fans`) parts by its genes.
        let fan_end = self.graph.edges[edge].fan.filter(|&fan| !self.genes.is_fan_split(fan)).is_some_and(|fan| {
            let data = &self.graph.fans[fan];
            let at_source = data.direction == FanDirection::Outgoing;
            router.implicit_bundle(edge, at_source).is_some()
        });
        let Some(anchor) = self.mate(router, usage, edge).or(fan_end.then_some(None)) else {
            router.bundle_sides.insert(edge, (own_sides, true));
            return Some(self.alone_pin(router, edge, own_sides, true));
        };
        // A straight mate's port is the bundle's: the line joins it there.
        let mut pin = pin;
        if let Some((at_source, port)) = anchor {
            if at_source {
                (pin.0.source_pin, pin.0.source) = (Some(port), Vec::new());
            } else {
                (pin.0.target_pin, pin.0.target) = (Some(port), Vec::new());
            }
        }
        let extra = self.settings.routing.bundle_extra_bends;
        // The bundle's pin with its far ends facing back; with them on the sides of the line's own best route;
        // with them as the genes leave them.
        let mut variants = vec![pin.clone()];
        if !pin.2.outgoing.is_empty() || !pin.2.incoming.is_empty() {
            let genes_sides = genes.avoided_sides.get(&edge).cloned().unwrap_or_default();
            let (mut own, mut free) = (pin.1.clone().unwrap_or_default(), pin.1.clone().unwrap_or_default());
            if !pin.2.outgoing.is_empty() {
                own.outgoing = only(own_sides[0]);
                free.outgoing = genes_sides.outgoing.clone();
            }
            if !pin.2.incoming.is_empty() {
                own.incoming = only(own_sides[1]);
                free.incoming = genes_sides.incoming.clone();
            }
            variants.push((pin.0.clone(), Some(own), AvoidedSides::default()));
            variants.push((pin.0.clone(), Some(free), AvoidedSides::default()));
        }
        let held = [true, false].map(|at_source| router.implicit_bundle(edge, at_source).is_some());
        // A straight line is never bent for its bundle: it joins only where it stays straight.
        let allowed = if own_bends == 0 { 0 } else { own_bends + extra };
        let band = self.graph.band(edge).is_some();
        // The first variant, where the pin has far ends facing back across the bundle's side: the member leaves its
        // own node the way its bundle enters the shared one. A band's, or a declared fan's member's.
        let faces = (band || fan_end) && (!pin.2.outgoing.is_empty() || !pin.2.incoming.is_empty());
        // A variant taken keeps the sides its trial measured: the laying that follows takes no other.
        // Of the variants within the limit, the fewest bends, then the fewest crossings, then the first; but the facing
        // variant of a band or of a declared fan's member outranks them where it costs at most
        // `routing.bundle_extra_bends` bends more than the fewest, no crossing more and no more length: the member then
        // joins its trunk on the trunk's way instead of meeting it before the head — the fan geometrically whole, less
        // line drawn. A thin line of no fan keeps the fewest bends.
        let choose = |router: &mut Router, usage: &mut HubUsage, variants: Vec<Pin>| {
            // A variant with the ports and sides of an earlier one lays the same route and loses the tie by its order:
            // not laid again.
            let repeats: Vec<bool> = variants
                .iter()
                .enumerate()
                .map(|(index, variant)| variants[..index].iter().any(|earlier| earlier.0 == variant.0 && earlier.1 == variant.1))
                .collect();
            let laid_variants: Vec<_> = variants
                .into_iter()
                .enumerate()
                .filter(|&(order, _)| !repeats[order])
                .filter_map(|(order, variant)| {
                    let (bends, crossings, sides, turns, length, jogs, by_order) =
                        laid(router, usage, Avoided { sides: variant.1.as_ref(), ports: Some(&variant.0), extra_ports: true })?;
                    let facing = faces && order == 0;
                    // At an end no bundle holds, a side other than the line's own that bends more only to turn at once
                    // where its own side heads, or to jog back to its first way, is a detour.
                    let detour = bends > own_bends
                        && (0..2).any(|end| {
                            !held[end] && sides[end] != own_sides[end] && (jogs[end] || turns.is_some_and(|turns| turns[end] == own_sides[end]))
                        });
                    // A band never leaves its band fan for a bend or a crossing, nor a member its declared fan at the
                    // fan's shared node: the limit holds the other thin lines alone.
                    (band || fan_end || (bends <= allowed && crossings <= own_crossings && by_order == 0 && !detour)).then(|| {
                        ((bends, crossings, order), length, facing, sides, (variant.0, Some(AvoidedSides { outgoing: only(sides[0]), incoming: only(sides[1]) }), variant.2))
                    })
                })
                .collect();
            let best = laid_variants.iter().min_by_key(|variant| variant.0)?;
            let (fewest, best_length) = (best.0, best.1);
            let facing = laid_variants
                .iter()
                .find(|variant| variant.2 && variant.0 .0 <= fewest.0 + extra && variant.0 .1 <= fewest.1 && variant.1 <= best_length);
            let chosen = facing.unwrap_or(best);
            Some((chosen.3, chosen.4.clone()))
        };
        // The layout's pins — a move's wish for the member alone, as `reroute chain-ports` sets one — hold only where
        // they lay: where no variant lays on them, the variants are laid again without them, and the member joins its
        // bundle by the bundle's side before it would go alone.
        let genes_pins = genes.avoided_ports.get(&edge).map(|ports| [ports.source_pin, ports.target_pin]).unwrap_or_default();
        let unpinned: Vec<Pin> = variants
            .iter()
            .filter_map(|variant| {
                let mut ports = variant.0.clone();
                let mut dropped = false;
                for (end, at_source) in [(0, true), (1, false)] {
                    let pin = if at_source { &mut ports.source_pin } else { &mut ports.target_pin };
                    if pin.is_some() && *pin == genes_pins[end] && anchor.is_none_or(|(anchored, _)| anchored != at_source) {
                        *pin = None;
                        dropped = true;
                    }
                }
                dropped.then(|| (ports, variant.1.clone(), variant.2.clone()))
            })
            .collect();
        let chosen = choose(router, usage, variants).or_else(|| choose(router, usage, unpinned));
        let Some((sides, chosen)) = chosen else {
            router.bundle_sides.insert(edge, (own_sides, true));
            return Some(self.alone_pin(router, edge, own_sides, true));
        };
        router.bundle_sides.insert(edge, (sides, false));
        Some(chosen)
    }

    /// Whether a mate of the relation in an implicit bundle, at either end, may still share the bundle with it: one laid
    /// on the bundle's side there or decided to join it — Some(None) —, or one not laid yet whose own route — laid alone
    /// by the slots, the trial taken back — is not straight, or runs straight into the bundle's side: a straight line
    /// never bends for its group, but its group may join it; its port there is then the bundle's — Some(Some(end, port)).
    /// None — no mate may: the bundle is one line, no bundle.
    #[allow(clippy::type_complexity)]
    fn mate(&self, router: &mut Router, usage: &mut HubUsage, edge: usize) -> Option<Option<(bool, (Side, i32))>> {
        let graph = self.graph;
        let prices = PathPrices { forced_side: None, own_step: NO_PULL, frame_factor: self.frame_factor };
        let mut anchor = None;
        for at_source in [true, false] {
            let Some((side, members)) = router.implicit_bundle(edge, at_source).cloned() else { continue };
            if self.taken_port(router, edge, at_source, side, &members).is_some() {
                return Some(None);
            }
            let node = if at_source { graph.edges[edge].source } else { graph.edges[edge].target };
            for &other in members.iter().filter(|&&other| other != edge) {
                match router.bundle_sides.get(&other) {
                    Some(&(_, alone)) if !alone => return Some(None),
                    Some(_) => continue,
                    None if router.routes[other].is_some() => continue,
                    None => {}
                }
                let laid = self.placed(router, usage, other, Avoided::NONE, prices).map(|route| {
                    let port = &router.slots.ports[if graph.edges[other].source == node { route.source_port } else { route.target_port }];
                    (route.points.len() <= 2, (port.side, port.offset))
                });
                match laid {
                    Some((false, _)) => return Some(None),
                    Some((true, port)) if port.0 == side => anchor = anchor.or(Some((at_source, port))),
                    _ => {}
                }
            }
        }
        anchor.map(Some)
    }

    /// The pin of a bundle's member that goes alone: the sides of its own best free route at each end the
    /// search's genes leave open, its genes elsewhere.
    fn alone_pin(&self, router: &Router, edge: usize, best: [Side; 2], off_mates: bool) -> Pin {
        let mut ports = self.genes.avoided_ports.get(&edge).cloned().unwrap_or_default();
        // Alone, it shares no port with a mate: a shared port would hold the two as one bundle at the side,
        // whatever lines enter it between their ways.
        let graph = self.graph;
        for at_source in [true, false] {
            let Some((_, members)) = router.implicit_bundle(edge, at_source).filter(|_| off_mates) else { continue };
            let node = if at_source { graph.edges[edge].source } else { graph.edges[edge].target };
            for &other in members.iter().filter(|&&other| other != edge) {
                let Some(laid) = router.routes[other].as_ref() else { continue };
                let port = &router.slots.ports[if graph.edges[other].source == node { laid.source_port } else { laid.target_port }];
                let avoided = if at_source { &mut ports.source } else { &mut ports.target };
                if !avoided.contains(&port.offset) {
                    avoided.push(port.offset);
                }
            }
        }
        let mut sides = self.genes.avoided_sides.get(&edge).cloned().unwrap_or_default();
        let only = |side: Side| (0..SIDES).filter(|&other| other != side).collect::<Vec<Side>>();
        if !sides.outgoing.contains(&best[0]) {
            sides.outgoing = only(best[0]);
        }
        if !sides.incoming.contains(&best[1]) {
            sides.incoming = only(best[1]);
        }
        (ports, Some(sides), AvoidedSides::default())
    }

    /// A line alone at both its ends — in no bundle at either, no fan, no strict flow, no end pinned, not on its
    /// parent's path — laid with two bends or more takes the free side with the fewest bends, then the shortest: it
    /// is laid again out of each other side of each end its genes leave open, every trial taken back, and the best
    /// stays. The new path, or None — its route stays as it was.
    fn fewest_bends(&self, router: &mut Router, usage: &mut HubUsage, edge: usize, path: &HubPath) -> Option<HubPath> {
        let (graph, genes) = (self.graph, self.genes);
        let route = router.routes[edge].clone()?;
        let measure = |route: &Route| {
            let length: i64 = route.points.windows(2).map(|pair| i64::from((pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs())).sum();
            (route.points.len().saturating_sub(2), length)
        };
        let ports = genes.avoided_ports.get(&edge);
        let alone = graph.edges[edge].fan.is_none()
            && crate::flows::strict_avoided_sides(graph, genes, edge).is_none()
            && ports.is_none_or(|ports| ports.source_pin.is_none() && ports.target_pin.is_none())
            && (self.inherited_paths.is_none() || self.changed.contains(&edge))
            && [true, false].into_iter().all(|at_source| router.implicit_bundle(edge, at_source).is_none());
        let current = measure(&route);
        if !alone || current.0 < 2 {
            return None;
        }
        let group = router.trunk_group(edge);
        // The state the line lies in, to come back to exactly — its lanes in the order they came — when no side is better.
        let (saved, lanes) = (router.routes.clone(), router.lane_snapshot());
        router.release(edge);
        usage.release(path, group);
        let prices = PathPrices { forced_side: None, own_step: NO_PULL, frame_factor: self.frame_factor };
        let genes_sides = genes.avoided_sides.get(&edge).cloned().unwrap_or_default();
        let forced = |at_source: bool, side: usize| {
            let mut sides = genes_sides.clone();
            *(if at_source { &mut sides.outgoing } else { &mut sides.incoming }) = (0..SIDES).filter(|&other| other != side).collect();
            sides
        };
        let mut best: Option<((usize, i64), AvoidedSides)> = None;
        for (at_source, now) in [(true, route.source_side), (false, route.target_side)] {
            let open = if at_source { &genes_sides.outgoing } else { &genes_sides.incoming };
            for side in (0..SIDES).filter(|&side| side != now && !open.contains(&side)) {
                let sides = forced(at_source, side);
                let avoided = Avoided { sides: Some(&sides), ports, extra_ports: true };
                let laid = self.placed(router, usage, edge, avoided, prices).as_ref().map(measure);
                if let Some(laid) = laid.filter(|laid| *laid < current && best.as_ref().is_none_or(|(least, _)| laid < least)) {
                    best = Some((laid, sides));
                }
            }
        }
        if let Some((_, sides)) = best {
            let avoided = Avoided { sides: Some(&sides), ports, extra_ports: true };
            if let Some((better, _)) = route_by_hubs(router, self.hubs, usage, edge, avoided, false, self.tries, prices) {
                return Some(better);
            }
        }
        router.relay(Vec::new(), &saved, &lanes);
        usage.occupy(path, group);
        None
    }

    /// The ends of a relation at which it belongs to an implicit bundle (`implicit_bundle`): at an end where a
    /// member is routed already, the port that member took there; at an end where none is, every side but the one
    /// the bundle lies beyond; at its other end, unless a bundle holds that end too, the side facing back across the
    /// bundle's side, which the fallback keeps as the third. None — the relation is in no implicit bundle. A pin of the
    /// layout holds at an end no bundle holds; at the bundle's own end it yields to the bundle's port and side.
    fn bundle_pin(&self, router: &Router, edge: usize) -> Option<(AvoidedPorts, Option<AvoidedSides>, AvoidedSides)> {
        let mut ports = self.genes.avoided_ports.get(&edge).cloned().unwrap_or_default();
        let mut sides = self.genes.avoided_sides.get(&edge).cloned().unwrap_or_default();
        let mut facing = AvoidedSides::default();
        let bundles = [true, false].map(|at_source| router.implicit_bundle(edge, at_source).cloned());
        for at_source in [true, false] {
            let pinned = if at_source { ports.source_pin } else { ports.target_pin };
            let all_but = |side: usize| (0..SIDES).filter(|&other| other != side).collect::<Vec<usize>>();
            let Some((side, members)) = &bundles[usize::from(!at_source)] else {
                // An end the layout pins, outside a bundle, keeps its port.
                if pinned.is_some() {
                    continue;
                }
                // The far end of a bundle's member faces back across the bundle's side.
                if let Some((side, _)) = &bundles[usize::from(at_source)] {
                    let far = all_but(OPPOSITE_SIDE[*side]);
                    *(if at_source { &mut facing.outgoing } else { &mut facing.incoming }) = far.clone();
                    *(if at_source { &mut sides.outgoing } else { &mut sides.incoming }) = far;
                }
                continue;
            };
            // The bundle's side, and its port where a member took one, outrank the sides and ports the genes avoid at
            // that end: the loop never parts a group. So do they the port the layout pins there — a pin a move set for
            // the member alone, as `reroute chain-ports` sets one: the member joins its mates' port, and a pin off the
            // bundle's side is dropped. A pin on the side, while no mate took a port, is the bundle's port to come.
            let pin = match self.taken_port(router, edge, at_source, *side, members) {
                Some(port) => Some(port),
                None => pinned.filter(|pin| pin.0 == *side),
            };
            if at_source {
                ports.source_pin = pin;
            } else {
                ports.target_pin = pin;
            }
            if pin.is_some() && pin != pinned {
                *(if at_source { &mut ports.source } else { &mut ports.target }) = Vec::new();
            }
            *(if at_source { &mut sides.outgoing } else { &mut sides.incoming }) = all_but(*side);
        }
        bundles.iter().any(Option::is_some).then_some((ports, Some(sides), facing))
    }

    /// The port of an implicit bundle's side at an end that a member routed before this one took, one that went alone
    /// aside: the bundle's port. A member the side was shut to holds none.
    fn taken_port(&self, router: &Router, edge: usize, at_source: bool, side: Side, members: &[usize]) -> Option<(Side, i32)> {
        let graph = self.graph;
        let node = if at_source { graph.edges[edge].source } else { graph.edges[edge].target };
        members.iter().filter(|&&other| other != edge && !router.bundle_sides.get(&other).is_some_and(|decided| decided.1)).find_map(|&other| {
            let route = router.routes[other].as_ref()?;
            let port = &router.slots.ports[if graph.edges[other].source == node { route.source_port } else { route.target_port }];
            (port.side == side).then_some((port.side, port.offset))
        })
    }

    /// A declared fan's member at its far end: the implicit bundle there joined — its port where a mate
    /// took one, else its side —, within the limit of a lone line against the route the tree's shape gives it:
    /// at most `routing.bundle_extra_bends` bends more, none for a straight one, and no crossing more. The sides and
    /// ports of the joined route, or None — the shape's route stands.
    fn far_bundle(&self, router: &mut Router, usage: &mut HubUsage, edge: usize, outgoing: bool, avoided: Avoided, prices: PathPrices) -> Option<(AvoidedSides, AvoidedPorts)> {
        let at_source = !outgoing;
        let (side, members) = router.implicit_bundle(edge, at_source).cloned()?;
        let taken = self.taken_port(router, edge, at_source, side, &members);
        let only = |side: Side| (0..SIDES).filter(|&other| other != side).collect::<Vec<Side>>();
        let (mut sides, mut ports) = (avoided.sides.cloned().unwrap_or_default(), avoided.ports.cloned().unwrap_or_default());
        *(if at_source { &mut sides.outgoing } else { &mut sides.incoming }) = only(side);
        if let Some(port) = taken {
            // The bundle's port outranks the ports the genes avoid at that end.
            if at_source {
                (ports.source_pin, ports.source) = (Some(port), Vec::new());
            } else {
                (ports.target_pin, ports.target) = (Some(port), Vec::new());
            }
        }
        let shape = self.trial(router, usage, edge, avoided, prices)?;
        if shape.2[usize::from(!at_source)] == side && taken.is_none() {
            return None;
        }
        let joined = self.trial(router, usage, edge, Avoided { sides: Some(&sides), ports: Some(&ports), extra_ports: avoided.extra_ports }, prices)?;
        let allowed = if shape.0 == 0 { 0 } else { shape.0 + self.settings.routing.bundle_extra_bends };
        // A band joins its band fan whatever it costs.
        (self.graph.band(edge).is_some() || (joined.0 <= allowed && joined.1 <= shape.1 && joined.6 == 0)).then_some((sides, ports))
    }

    /// The port of a strict fan's node that a member of the fan routed before this one took: the avoided ports of the
    /// relation with that port pinned at the fan's end. None — no strict fan, or none of its members routed yet.
    fn strict_pin(&self, router: &Router, edge: usize) -> Option<(AvoidedPorts, Option<AvoidedSides>, AvoidedSides)> {
        let graph = self.graph;
        let fan = &graph.strict_fans[graph.strict_fan_of_edge.get(edge).copied().flatten()?];
        let at = |other: usize, route: &Route| if graph.edges[other].source == fan.node { route.source_port } else { route.target_port };
        let port = fan.edges.iter().filter(|&&other| other != edge).find_map(|&other| {
            let route = router.routes[other].as_ref()?;
            Some(&router.slots.ports[at(other, route)])
        })?;
        let mut ports = self.genes.avoided_ports.get(&edge).cloned().unwrap_or_default();
        if graph.edges[edge].source == fan.node {
            ports.source_pin = Some((port.side, port.offset));
        } else {
            ports.target_pin = Some((port.side, port.offset));
        }
        Some((ports, None, AvoidedSides::default()))
    }

    fn route_pinned(
        &self,
        router: &mut Router,
        usage: &mut HubUsage,
        edge: usize,
        pin: Option<(&AvoidedPorts, Option<&AvoidedSides>, &AvoidedSides)>,
    ) -> Option<HubPath> {
        let (graph, genes, hubs) = (self.graph, self.genes, self.hubs);
        // A relation of a strict fan keeps the fan's sides: they outrank the sides the search forbids.
        let strict = crate::flows::strict_avoided_sides(graph, genes, edge);
        let avoided = Avoided {
            sides: strict.as_ref().or(pin.and_then(|(_, sides, _)| sides)).or_else(|| genes.avoided_sides.get(&edge)),
            ports: pin.map(|(ports, _, _)| ports).or(genes.avoided_ports.get(&edge)),
            extra_ports: true,
        };
        if self.has_parent && !self.changed.contains(&edge) {
            stats::add(&stats::KEPT, 1);
        }
        // A path the move left alone stands, but where a mate of its bundle was laid anew and moved the bundle's port
        // away from it: the member follows the port its bundle pins. With no mate laid anew, the path stands
        // as its parent laid it: an unchanged child lays as its parent.
        let mate_anew = [true, false].into_iter().any(|at_source| {
            router.implicit_bundle(edge, at_source)
                .is_some_and(|(_, members)| members.iter().any(|&other| other != edge && self.changed.contains(&other)))
        });
        let keeps_pin = |path: &HubPath| {
            !mate_anew
                || pin.is_none_or(|(ports, _, _)| {
                    ports.source_pin.is_none_or(|(side, offset)| (path.source_key.1, path.source_key.2) == (side, offset))
                        && ports.target_pin.is_none_or(|(side, offset)| path.target_key.is_some_and(|key| (key.1, key.2) == (side, offset)))
                })
        };
        let inherited = self.inherited(router, edge).filter(keeps_pin);
        let prices = PathPrices { forced_side: None, own_step: NO_PULL, frame_factor: self.frame_factor };
        let inherited = inherited.and_then(|path| match realize(router, hubs, &path, edge, End::Port, NO_PULL) {
            Realized::Route(route, _) => {
                usage.occupy(&path, router.trunk_group(edge));
                router.commit(route);
                stats::add(&stats::INHERITED, 1);
                Some(path)
            }
            _ => None,
        });
        if inherited.is_some() {
            return inherited;
        }
        // The port a member of its group took before it and the far side facing back across it: the
        // fallback keeps them, so a line never leaves its group's trunk or its fan's shape for a route the pin did not
        // forbid.
        let facing = pin.map(|(_, _, facing)| facing).filter(|facing| !facing.outgoing.is_empty() || !facing.incoming.is_empty());
        let group_port = pin.map(|(ports, _, _)| AvoidedPorts { source_pin: ports.source_pin, target_pin: ports.target_pin, ..AvoidedPorts::default() });
        let group_port = group_port.filter(|ports| ports.source_pin.is_some() || ports.target_pin.is_some());
        let anew = |router: &mut Router, usage: &mut HubUsage, avoided: Avoided| {
            let stuck_before = router.stuck.borrow().len();
            route_by_hubs(router, hubs, usage, edge, avoided, strict.is_some(), self.tries, prices).or_else(|| {
                // A band its fan or bundle holds stays stuck where its way found no room: the corridor takes rails.
                if pin.is_some() && self.held_band_stuck(router, edge, stuck_before) {
                    return None;
                }
                // Fallback move: without forbidden sides. The sides of a strict fan are a rule, not a wish: no route
                // by other sides.
                let free = Avoided { extra_ports: avoided.extra_ports, ports: group_port.as_ref(), sides: facing };
                (avoided != free && strict.is_none()).then(|| {
                    route_by_hubs(router, hubs, usage, edge, free, strict.is_some(), self.tries, prices)
                })?
            })
        };
        if self.settings.routing.ports_per_side <= 1 || router.journaling() {
            return anew(router, usage, avoided).map(|(path, _)| path);
        }
        // A route by an extra port whose line crosses another is laid again on the middle ports alone, and the
        // cheaper of the two by the router's price stays: the hub path does not see the crossings an extra port
        // leads to.
        let (mark, usage_mark) = (router.mark(), usage.mark());
        let with_extra = anew(router, usage, avoided);
        let extra_taken = router.routes[edge].as_ref().is_some_and(|route| {
            let ports = &router.slots.ports;
            (ports[route.source_port].extra || ports[route.target_port].extra) && router.crosses_others(route)
        });
        let chosen = match with_extra {
            Some((path, extra_price)) if extra_taken => {
                let extra_route = router.routes[edge].clone();
                router.rollback(mark);
                usage.rollback(&usage_mark);
                match anew(router, usage, Avoided { extra_ports: false, ..avoided }) {
                    Some((middle, price)) if price <= extra_price => Some(middle),
                    _ => {
                        router.rollback(mark);
                        usage.rollback(&usage_mark);
                        router.commit(extra_route.expect("routed with an extra port"));
                        usage.occupy(&path, router.trunk_group(edge));
                        Some(path)
                    }
                }
            }
            other => other.map(|(path, _)| path),
        };
        router.end_journal();
        chosen
    }
}

/// Loose fans routed as one tree: a fan of two relations or more that is no block and not split, none of whose
/// relations keeps the sides of a strict fan.
pub fn tree_fans(graph: &DiagramGraph, genes: &Laying, blocks: &BTreeMap<usize, FanBlockGeometry>) -> BTreeSet<usize> {
    let strict = |edge: usize| crate::flows::strict_avoided_sides(graph, genes, edge).is_some();
    (0..graph.fans.len())
        .filter(|fan| {
            let edges = &graph.fans[*fan].edges;
            edges.len() >= 2 && !blocks.contains_key(fan) && !genes.is_fan_split(*fan) && !edges.iter().any(|&edge| strict(edge))
        })
        .collect()
}

/// A loose fan as one tree. While no relation of the fan is routed anew, the parent's paths are laid again: in the
/// order of the genes' shape, or one by one as drawn when the genes have none (`NO_SHAPE`). Otherwise, for each hub side — the genes' side alone while they have one and it
/// fits — and each order, the farthest end first and the nearest first, the relations are routed over hubs with the
/// side forced and a step along the tree's own lines priced `routing.fan_tree_step`; the lines one by one are a shape
/// too, in the routing order alone. Each shape is measured by the score before labels — it counts the lines as the
/// score counts them, a piece the fan's lines share once — and taken back. The cheapest shape
/// is laid. Returns the shape for the genes and the hub paths, or None when no shape fits.
pub fn route_fan_tree(
    router: &mut Router,
    usage: &mut HubUsage,
    single: &SingleRouting,
    fan: usize,
    order: &[usize],
) -> Option<(u8, Vec<(usize, HubPath)>)> {
    let shapes = |router: &mut Router, usage: &mut HubUsage, sides: &[u8]| tree_shapes(router, usage, single, fan, order, sides, false);
    // In the search (`routing.first_tree_shape`) a tree is laid in the shape its genes keep, that one alone; without
    // one, or when it does not fit, a few shapes are measured — the side facing the ends and any side, each both
    // ways, and the lines one by one —, and when none of them fits the first shape of all that fits stays.
    if single.settings.routing.first_tree_shape {
        let first = |router: &mut Router, usage: &mut HubUsage, codes: &[u8]| tree_shapes(router, usage, single, fan, order, codes, true);
        let any = |router: &mut Router, usage: &mut HubUsage| {
            let codes = first_fit_shapes(router, single.genes, fan, order);
            // `routing.tree_shapes_measured`: the shapes of a tree in the order that lays the cheapest first most often —
            // the first side nearest end first, any side both ways, the first side farthest first, the lines one by one
            // —, measured until that many fit.
            let measured = single.settings.routing.tree_shapes_measured;
            if measured > 0 && !single.genes.is_fan_loose(fan) {
                let first_side = codes[0];
                let mut attempts: Vec<(u8, bool)> = Vec::new();
                for attempt in [(first_side, true), (FREE_HUB_SIDE, false), (FREE_HUB_SIDE, true), (first_side, false), (SEPARATE_LINES, false)] {
                    if !attempts.contains(&attempt) {
                        attempts.push(attempt);
                    }
                }
                return shape_attempts(router, usage, single, fan, order, &attempts, false, measured)
                    .or_else(|| first(router, usage, &codes));
            }
            let few: Vec<u8> = if single.genes.is_fan_loose(fan) {
                codes.clone()
            } else {
                codes.iter().copied().take(1).chain([FREE_HUB_SIDE, SEPARATE_LINES]).collect()
            };
            shapes(router, usage, &few).or_else(|| first(router, usage, &codes))
        };
        return match single.genes.fan_hub_sides.get(&fan) {
            Some(&shape) => inherit_tree(router, usage, single, order, shape)
                .or_else(|| first(router, usage, &[shape]))
                .or_else(|| any(router, usage)),
            None => match inherit_tree(router, usage, single, order, SEPARATE_LINES) {
                Some((_, paths)) => Some((NO_SHAPE, paths)),
                None => any(router, usage),
            },
        };
    }
    match single.genes.fan_hub_sides.get(&fan) {
        Some(&shape) => inherit_tree(router, usage, single, order, shape)
            .or_else(|| shapes(router, usage, &[shape & !NEAREST_FIRST]))
            .or_else(|| {
                let sides = tree_sides(router, single.genes, fan, order);
                shapes(router, usage, &sides)
            }),
        // A layout drawn without the tree keeps its lines while the move leaves them alone: they are laid again one
        // by one, as drawn, and the genes get no shape.
        None => match inherit_tree(router, usage, single, order, SEPARATE_LINES) {
            Some((_, paths)) => Some((NO_SHAPE, paths)),
            None => {
                let sides = tree_sides(router, single.genes, fan, order);
                shapes(router, usage, &sides)
            }
        },
    }
}

/// Fan trunk over hubs: path from the shared node side to the target-side hub at the spine, placement until it
/// meets the spine. Returns the hub path and the trunk — the shared node's port and crossings.
pub fn trunk_by_hubs(
    router: &Router,
    hubs: &HubGraph,
    usage: &HubUsage,
    goal: &TrunkGoal,
    tries: usize,
    frame_factor: f64,
) -> Option<(HubPath, (usize, Vec<usize>))> {
    let graph = router.graph();
    let fan = graph.edges[goal.edge].fan.expect("fan relation");
    let members = &graph.fans[fan].members;
    // Hubs at the spine: hubs on target sides facing the spine — the spine band is there.
    let vertical = goal.x0 == goal.x1;
    let target_hubs: Vec<usize> = members
        .iter()
        .flat_map(|&member| (0..SIDES).map(move |side| (member, side)))
        .filter(|&(member, side)| {
            let hub = hubs.side_hub(member, side);
            let lane = hubs.lane_of_step(hub, if vertical { DOWN } else { RIGHT });
            let line = if vertical { goal.x0 } else { goal.y0 };
            line >= lane.from && line <= lane.to
        })
        .map(|(member, side)| hubs.side_hub(member, side))
        .collect();
    if target_hubs.is_empty() {
        return None;
    }
    let request = HubRequest {
        edge: goal.edge,
        start_node: goal.common_node,
        outgoing: goal.outgoing,
        target: HubTarget::Hubs(target_hubs),
        avoided: Avoided::NONE,
        own_trunk: false,
        prices: PathPrices { forced_side: None, own_step: NO_PULL, frame_factor },
    };
    match laid(router, hubs, usage, &request, End::Spine(goal), tries)? {
        (path, Realized::Trunk(port, crossings)) => Some((path, (port, crossings))),
        _ => None,
    }
}

/// A fan trunk laid on a hub path found before — the parent's — placed on rails until it meets the spine. Returns
/// the path and the trunk as `trunk_by_hubs` does, or None when the path finds no room here.
pub fn trunk_on_path(router: &Router, hubs: &HubGraph, path: &HubPath, goal: &TrunkGoal) -> Option<(HubPath, (usize, Vec<usize>))> {
    match realize(router, hubs, path, goal.edge, End::Spine(goal), NO_PULL) {
        Realized::Trunk(port, crossings) => Some((path.clone(), (port, crossings))),
        _ => None,
    }
}

/// The hub sides a tree tries: every side of the shared node with an open port that no relation of the fan forbids at
/// that end; then any side — each line takes the side it likes, so ends on two sides may take two trunks; then the
/// lines one by one, as without the tree.
fn tree_sides(router: &Router, genes: &Laying, fan: usize, order: &[usize]) -> Vec<u8> {
    let data = &router.graph().fans[fan];
    let outgoing = data.direction == FanDirection::Outgoing;
    let forbidden = |side: usize| {
        order.iter().any(|edge| {
            genes.avoided_sides.get(edge).is_some_and(|avoided| {
                if outgoing { avoided.outgoing.contains(&side) } else { avoided.incoming.contains(&side) }
            })
        })
    };
    let ports = &router.slots.ports_by_node[data.common_node];
    let open = |side: usize| !forbidden(side) && ports[side].iter().any(|&port| router.port_is_open(port));
    // A loose fan — one that could be a block — tries three shapes: one trunk out of the side facing its members, or
    // any side when that one is shut; the trunk out of the facing side with every end entered by the side that faces
    // back; and the lines one by one.
    if genes.is_fan_loose(fan) {
        let facing = facing_hub_side(router.graph(), genes, fan).filter(|&side| open(side as usize));
        let mut shapes = vec![facing.unwrap_or(FREE_HUB_SIDE)];
        if let Some(side) = facing {
            shapes.push(side + FACING_ENDS);
        }
        // Each member by the side of the shared node its other node lies beyond: the shape that holds when the
        // facing side is not theirs.
        if facing.is_some() {
            shapes.push(FREE_HUB_SIDE);
        }
        shapes.push(SEPARATE_LINES);
        return shapes;
    }
    let mut sides: Vec<u8> = (0..ports.len()).filter(|&side| open(side)).map(|side| side as u8).collect();
    sides.extend([FREE_HUB_SIDE, SEPARATE_LINES]);
    sides
}

/// The shapes a tree laid in one shape tries in turn, the first that fits staying: those of `tree_sides`, the side
/// facing its ends first, each with the farthest end first.
fn first_fit_shapes(router: &Router, genes: &Laying, fan: usize, order: &[usize]) -> Vec<u8> {
    let mut codes = tree_sides(router, genes, fan, order);
    if let Some(facing) = facing_hub_side(router.graph(), genes, fan)
        && let Some(at) = codes.iter().position(|&code| code == facing)
    {
        let code = codes.remove(at);
        codes.insert(0, code);
    }
    codes
}

/// Every shape of a fan tree a layout may keep in its genes: each hub side and free, farthest or nearest end first,
/// the side facing the ends with every end entered by the side facing back for a loose fan, and the lines one by one.
pub fn every_tree_shape(graph: &DiagramGraph, genes: &Laying, fan: usize) -> Vec<u8> {
    let mut codes: Vec<u8> = (0..=FREE_HUB_SIDE).flat_map(|side| [side, side + NEAREST_FIRST]).collect();
    if genes.is_fan_loose(fan)
        && let Some(facing) = facing_hub_side(graph, genes, fan)
    {
        codes.push(facing + FACING_ENDS);
    }
    codes.push(SEPARATE_LINES);
    codes
}

/// Whether an end of a relation is free to join an implicit bundle: any end but a loop's — a declared fan's
/// members too, so a line drawn alike into the fan's side joins its trunk.
fn bundles_at(graph: &DiagramGraph, edge: usize, _at_source: bool) -> bool {
    let data = &graph.edges[edge];
    data.source != data.target
}

/// The crossings a port shared with a mate of its bundle forces: at an end whose
/// port a mate laid already shares, the two come along the side from opposite ways — one from beyond each end of the
/// stretch between them —, and a line of another relation that enters or leaves that side level with the node inside
/// that stretch crosses one of them whatever the order of the ends there: a band entering between a mate from above
/// and a mate from below. A line laid counts by its end; one not laid yet by its other node, beyond the side and
/// level with the node only inside the stretch.
fn split_crossings(graph: &DiagramGraph, router: &Router, route: &Route) -> usize {
    forced_crossings(graph, router, route, false)
}

/// The crossings a port shared with a line of another trunk group forces: the same as
/// `split_crossings` for the lanes of a multiport — two looks, bands too — that come along the side from opposite
/// ways, a line of a third relation entering the side between them. The lines at the shared port itself are its lanes, ordered as they fork, and force none.
pub(crate) fn shared_crossings(graph: &DiagramGraph, router: &Router, route: &Route) -> usize {
    forced_crossings(graph, router, route, true)
}

/// The crossings of `split_crossings` — mates of the route's implicit bundle — or, `shared`, of `shared_crossings` —
/// lines of other trunk groups at its port.
fn forced_crossings(graph: &DiagramGraph, router: &Router, route: &Route, shared: bool) -> usize {
    let slots = &router.slots;
    let own_group = router.trunk_group(route.edge);
    let mate_of = |other: usize| {
        if shared { router.trunk_group(other) != own_group && !router.bundled(route.edge, other) } else { router.bundled(route.edge, other) }
    };
    // Where a route comes along the side to its end: the level of the piece before its end piece, or of its port when
    // it runs straight in.
    let approach = |laid: &Route, at_source: bool, vertical: bool| -> f64 {
        let points = &laid.points;
        let point = match (at_source, points.len() > 2) {
            (true, true) => points[2],
            (false, true) => points[points.len() - 3],
            (true, false) => points[0],
            (false, false) => points[points.len() - 1],
        };
        f64::from(if vertical { point.1 } else { point.0 })
    };
    let mut forced = 0;
    for at_source in [true, false] {
        let (node, port, side) = match at_source {
            true => (graph.edges[route.edge].source, route.source_port, route.source_side),
            false => (graph.edges[route.edge].target, route.target_port, route.target_side),
        };
        let vertical = side == LEFT || side == RIGHT;
        let hub = slots.node_boxes[node];
        let (span_low, span_high) = if vertical { (hub.y0, hub.y1) } else { (hub.x0, hub.x1) };
        let own = approach(route, at_source, vertical);
        // The mates laid that share the port, by the level they come along the side from.
        let mates: Vec<f64> = (0..graph.edges.len())
            .filter(|&other| other != route.edge && mate_of(other))
            .filter_map(|other| {
                let laid = router.routes[other].as_ref()?;
                let mate_at_source = graph.edges[other].source == node;
                (if mate_at_source { laid.source_port } else { laid.target_port } == port).then(|| approach(laid, mate_at_source, vertical))
            })
            .collect();
        for mate in mates {
            let (low, high) = (own.min(mate).max(span_low), own.max(mate).min(span_high));
            if low >= high {
                continue;
            }
            let apart = |other: usize| {
                if shared { router.trunk_group(other) != own_group } else { !router.bundled(route.edge, other) }
            };
            for other in (0..graph.edges.len()).filter(|&other| other != route.edge && apart(other)) {
                let data = &graph.edges[other];
                let (other_at_source, far) = match (data.source == node, data.target == node) {
                    (true, false) => (true, data.target),
                    (false, true) => (false, data.source),
                    _ => continue,
                };
                let between = match router.routes[other].as_ref() {
                    Some(laid) => {
                        let (end_side, end) = match other_at_source {
                            true => (laid.source_side, laid.points[0]),
                            false => (laid.target_side, laid.points[laid.points.len() - 1]),
                        };
                        let level = f64::from(if vertical { end.1 } else { end.0 });
                        let at_port = if other_at_source { laid.source_port } else { laid.target_port } == port;
                        end_side == side && low < level && level < high && !(shared && at_port)
                    }
                    None => {
                        let far_box = slots.node_boxes[far];
                        let beyond = match side {
                            LEFT => far_box.x1 <= hub.x0,
                            RIGHT => far_box.x0 >= hub.x1,
                            UP => far_box.y1 <= hub.y0,
                            _ => far_box.y0 >= hub.y1,
                        };
                        let (level_low, level_high) =
                            if vertical { (far_box.y0.max(hub.y0), far_box.y1.min(hub.y1)) } else { (far_box.x0.max(hub.x0), far_box.x1.min(hub.x1)) };
                        beyond && level_low < level_high && low < level_low && level_high < high
                    }
                };
                forced += usize::from(between);
            }
        }
    }
    forced
}

/// The relations drawn alike — one look, as a trunk keys them (`LineKey::compatible`) — that leave the end's node with
/// the relation (at the source) or enter it (at the target), each free to bundle there (`bundles_at`), the relation
/// itself among them.
fn alike_at(graph: &DiagramGraph, edge: usize, at_source: bool) -> Vec<usize> {
    let data = &graph.edges[edge];
    let node = if at_source { data.source } else { data.target };
    let keys = &graph.line_keys;
    let ends = if at_source { &graph.outgoing_edges[node] } else { &graph.incoming_edges[node] };
    ends.iter()
        .copied()
        .filter(|&other| {
            bundles_at(graph, other, at_source)
                && (keys.is_empty() || crate::looks::LineKey::compatible(&keys[other], &keys[edge], at_source))
        })
        .collect()
}

/// Whether an end of a relation may belong to an implicit bundle, whatever the slots: another relation drawn alike,
/// free to bundle there, leaves the node with it (at the source) or enters it (at the target).
pub(crate) fn may_bundle(graph: &DiagramGraph, edge: usize, at_source: bool) -> bool {
    bundles_at(graph, edge, at_source) && alike_at(graph, edge, at_source).len() >= 2
}

/// The side by which a member of a fan whose trunk leaves the shared node `hub` by `trunk` meets the trunk, in a
/// cross: a member wholly to one side of the shared node across the trunk's way, by its side toward the trunk; one
/// straight beyond, by the side facing back.
fn cross_side(graph: &DiagramGraph, slots: &SlotLayout, hub: usize, edge: usize, outgoing: bool, trunk: usize) -> usize {
    let hub_box = slots.node_boxes[hub];
    let member = slots.node_boxes[if outgoing { graph.edges[edge].target } else { graph.edges[edge].source }];
    let vertical = trunk == DOWN || trunk == UP;
    if vertical && member.x1 <= hub_box.x0 {
        RIGHT
    } else if vertical && member.x0 >= hub_box.x1 {
        LEFT
    } else if !vertical && member.y1 <= hub_box.y0 {
        DOWN
    } else if !vertical && member.y0 >= hub_box.y1 {
        UP
    } else {
        OPPOSITE_SIDE[trunk]
    }
}

/// The implicit bundle one end of a relation belongs to: the lines drawn alike that leave the end's
/// node with it (at the source) or enter it (at the target), bands and thin lines alike, a declared fan's members at
/// their far ends (`alike_at`), whose other nodes lie beyond the same side of the node, two or more: that side and the
/// relations. The side as C9 measures it: wholly beyond the node's box; a relation beyond two sides joins the one more
/// of them lie straight beyond, the side across on a tie.
pub(crate) fn implicit_bundle(graph: &DiagramGraph, slots: &SlotLayout, edge: usize, at_source: bool) -> Option<(usize, Vec<usize>)> {
    if !bundles_at(graph, edge, at_source) {
        return None;
    }
    let node = if at_source { graph.edges[edge].source } else { graph.edges[edge].target };
    let mut candidates = alike_at(graph, edge, at_source);
    // Two relations of one pair of nodes never part: on one trunk they would read as one relation.
    let twins = candidates.clone();
    candidates.retain(|&one| !twins.iter().any(|&other| other != one && graph.same_node_pair(one, other)));
    if candidates.len() < 2 || !candidates.contains(&edge) {
        return None;
    }
    let hub = slots.node_boxes[node];
    let beyond = |other: usize| {
        let far = slots.node_boxes[if at_source { graph.edges[other].target } else { graph.edges[other].source }];
        let horizontal = if far.x0 >= hub.x1 {
            Some(RIGHT)
        } else if far.x1 <= hub.x0 {
            Some(LEFT)
        } else {
            None
        };
        let vertical = if far.y0 >= hub.y1 {
            Some(DOWN)
        } else if far.y1 <= hub.y0 {
            Some(UP)
        } else {
            None
        };
        (horizontal, vertical)
    };
    let mut straight = [0usize; SIDES];
    for &other in &candidates {
        if let (Some(side), None) | (None, Some(side)) = beyond(other) {
            straight[side] += 1;
        }
    }
    let own_side = |other: usize| match beyond(other) {
        (Some(across), Some(vertical)) => Some(if straight[vertical] > straight[across] { vertical } else { across }),
        (Some(side), None) | (None, Some(side)) => Some(side),
        (None, None) => None,
    };
    // A member of a declared fan whose shared node this is stands on the side the fan's own direction groups give it
    // (`direction_sides`): a direction group of the fan joins a bundle whole or not at all, so its tree stays
    // one.
    let fan_sides: crate::hashing::HashMap<usize, BTreeMap<usize, usize>> = candidates
        .iter()
        .filter_map(|&other| graph.edges[other].fan.filter(|&fan| graph.fans[fan].common_node == node))
        .map(|fan| (fan, direction_sides(graph, slots, fan)))
        .collect();
    let side_of = |other: usize| match graph.edges[other].fan.and_then(|fan| fan_sides.get(&fan)) {
        Some(sides) => sides.get(&other).copied(),
        None => own_side(other),
    };
    let side = side_of(edge)?;
    let members: Vec<usize> = candidates.iter().copied().filter(|&other| side_of(other) == Some(side)).collect();
    (members.len() >= 2).then_some((side, members))
}

/// The line groups the implicit bundles join on this slot layout: the graph's groups — line and trunk groups —
/// of the members of each bundle (`implicit_bundle`) made one, the least of them. A group with a relation outside the
/// bundle — a declared fan whose member joins the bundle at its far end — stays its own: made one, the fan's
/// other lines would take the bundle's lines for their own trunk and run with them where they share no end, a
/// bus. Such a member joins by the bundle's port alone (`SingleRouting::far_bundle`). The router routes a bundle as
/// one group: its lines share its trunk past the first piece out of its port, where the guard lets them (a common
/// end).
pub(crate) fn bundle_groups(graph: &DiagramGraph, slots: &SlotLayout) -> crate::hashing::HashMap<u32, u32> {
    let mut parent: crate::hashing::HashMap<u32, u32> = crate::hashing::HashMap::default();
    fn root(parent: &crate::hashing::HashMap<u32, u32>, mut group: u32) -> u32 {
        while let Some(&up) = parent.get(&group).filter(|&&up| up != group) {
            group = up;
        }
        group
    }
    for edge in 0..graph.edges.len() {
        for at_source in [true, false] {
            let Some((_, members)) = implicit_bundle(graph, slots, edge, at_source).filter(|(_, members)| members[0] == edge) else { continue };
            for of in [|graph: &DiagramGraph, edge: usize| graph.edges[edge].group, DiagramGraph::trunk_group] {
                let whole = |member: usize| (0..graph.edges.len()).filter(|&other| of(graph, other) == of(graph, member)).all(|other| members.contains(&other));
                let roots: Vec<u32> = members.iter().filter(|&&member| whole(member)).map(|&member| root(&parent, of(graph, member))).collect();
                let Some(&least) = roots.iter().min() else { continue };
                for group in roots {
                    parent.insert(group, least);
                }
            }
        }
    }
    let groups: Vec<u32> = parent.keys().copied().collect();
    groups.into_iter().map(|group| (group, root(&parent, group))).filter(|(group, root)| group != root).collect()
}

/// The members of implicit bundles that came out alone: a relation with a bundle at an end whose port there no
/// other member's route shares — a bundle of one, which the port plan holds no end of (`port_plan::tree_ends`).
pub(crate) fn alone_members(graph: &DiagramGraph, slots: &SlotLayout, routes: &[Option<Route>]) -> Vec<usize> {
    (0..graph.edges.len())
        .filter(|&edge| {
            let Some(route) = routes[edge].as_ref() else { return false };
            let ends: Vec<(usize, usize, Vec<usize>)> = [true, false]
                .into_iter()
                .filter_map(|at_source| {
                    let (_, members) = implicit_bundle(graph, slots, edge, at_source)?;
                    let (node, port) = if at_source { (graph.edges[edge].source, route.source_port) } else { (graph.edges[edge].target, route.target_port) };
                    Some((node, port, members))
                })
                .collect();
            !ends.is_empty()
                && ends.iter().all(|(node, port, members)| {
                    !members.iter().filter(|&&other| other != edge).any(|&other| {
                        routes[other].as_ref().is_some_and(|mate| (if graph.edges[other].source == *node { mate.source_port } else { mate.target_port }) == *port)
                    })
                })
        })
        .collect()
}

/// By relation of a fan, the side of its shared node the other node lies beyond: wholly below, above, right or
/// left of its box. A member beyond two sides — diagonal — joins the one more of the fan's members lie straight beyond,
/// the side across on a tie.
pub(crate) fn direction_sides(graph: &DiagramGraph, slots: &SlotLayout, fan: usize) -> BTreeMap<usize, usize> {
    let data = &graph.fans[fan];
    let outgoing = data.direction == FanDirection::Outgoing;
    let hub = slots.node_boxes[data.common_node];
    let beyond = |edge: usize| {
        let other = slots.node_boxes[if outgoing { graph.edges[edge].target } else { graph.edges[edge].source }];
        let horizontal = if other.x0 >= hub.x1 {
            Some(RIGHT)
        } else if other.x1 <= hub.x0 {
            Some(LEFT)
        } else {
            None
        };
        let vertical = if other.y0 >= hub.y1 {
            Some(DOWN)
        } else if other.y1 <= hub.y0 {
            Some(UP)
        } else {
            None
        };
        (horizontal, vertical)
    };
    let mut straight = [0usize; SIDES];
    for &edge in &data.edges {
        match beyond(edge) {
            (Some(side), None) | (None, Some(side)) => straight[side] += 1,
            _ => {}
        }
    }
    data.edges
        .iter()
        .map(|&edge| {
            let side = match beyond(edge) {
                (Some(across), Some(vertical)) => if straight[vertical] > straight[across] { vertical } else { across },
                (Some(side), None) | (None, Some(side)) => side,
                // A member whose box overlaps the shared node's: no direction of its own.
                (None, None) => DOWN,
            };
            (edge, side)
        })
        .collect()
}

/// The side of a fan's shared node that faces its members: by the mean of the members' columns and of the rows between
/// them and the shared node, the larger offset deciding, rows on a tie. None — the members stand around it evenly.
fn facing_hub_side(graph: &DiagramGraph, genes: &Laying, fan: usize) -> Option<u8> {
    let data = &graph.fans[fan];
    let count = data.members.len() as f64;
    let across = data.members.iter().map(|&member| (genes.column[member] - genes.column[data.common_node]) as f64).sum::<f64>() / count;
    let down = data.members.iter().map(|&member| graph.rows_apart(&genes.row, data.common_node, member) as f64).sum::<f64>() / count;
    if across == 0.0 && down == 0.0 {
        None
    } else if down.abs() >= across.abs() {
        Some(if down > 0.0 { DOWN } else { UP } as u8)
    } else {
        Some(if across > 0.0 { RIGHT } else { LEFT } as u8)
    }
}

/// The share of a step along the tree's own lines for a hub side of the genes.
fn tree_pull(settings: &Settings, side: u8) -> f64 {
    if side == SEPARATE_LINES { NO_PULL } else { settings.routing.fan_tree_step }
}

/// The parent's tree laid again: every relation of the fan untouched by the move keeps its path, laid in the order of
/// the genes' shape with the same pull. None — a path no longer fits; nothing stays laid.
fn inherit_tree(
    router: &mut Router,
    usage: &mut HubUsage,
    single: &SingleRouting,
    order: &[usize],
    shape: u8,
) -> Option<(u8, Vec<(usize, HubPath)>)> {
    let hubs = single.hubs;
    let members: Vec<usize> =
        if shape & NEAREST_FIRST != 0 { order.iter().rev().copied().collect() } else { order.to_vec() };
    let paths: Vec<(usize, HubPath)> =
        members.iter().map(|&edge| single.inherited(router, edge).map(|path| (edge, path))).collect::<Option<_>>()?;
    if single.has_parent {
        stats::add(&stats::KEPT, paths.len());
    }
    let own_step = tree_pull(single.settings, shape & !(NEAREST_FIRST | FACING_ENDS));
    // A fan of several looks holds the hubs as one trunk group, though each look is a line group of its own.
    let mark = router.mark();
    let mut laid = 0;
    for (edge, path) in &paths {
        let Realized::Route(route, _) = realize(router, hubs, path, *edge, End::Port, own_step) else {
            break;
        };
        usage.occupy(path, router.trunk_group(*edge));
        router.commit(route);
        laid += 1;
    }
    if laid < paths.len() {
        for (edge, path) in &paths[..laid] {
            usage.release(path, router.trunk_group(*edge));
        }
        router.rollback(mark);
        router.end_journal();
        return None;
    }
    router.end_journal();
    stats::add(&stats::INHERITED, laid);
    Some((shape, paths))
}

/// The shapes of a tree on the given hub sides, both orders each: the cheapest is laid, the others are taken back.
/// Returns the shape for the genes — the side, plus `NEAREST_FIRST` when the nearest end went first — and the paths.
fn tree_shapes(
    router: &mut Router,
    usage: &mut HubUsage,
    single: &SingleRouting,
    fan: usize,
    order: &[usize],
    sides: &[u8],
    first_fit: bool,
) -> Option<(u8, Vec<(usize, HubPath)>)> {
    // Every side gives its attempts — a code and whether the nearest end goes first. First fit: the code names its
    // order too. A loose fan's trunk and the lines one by one are laid farthest end first only.
    let loose = single.genes.is_fan_loose(fan);
    let mut attempts: Vec<(u8, bool)> = Vec::new();
    for &full in sides {
        let code = if first_fit { full & !NEAREST_FIRST } else { full };
        let separate = code & !FACING_ENDS == SEPARATE_LINES;
        if first_fit {
            attempts.push((code, full & NEAREST_FIRST != 0 && !separate));
        } else if separate || loose {
            attempts.push((code, false));
        } else {
            attempts.extend([(code, false), (code, true)]);
        }
    }
    shape_attempts(router, usage, single, fan, order, &attempts, first_fit, usize::MAX)
}

/// A shape of a tree laid and taken back: its code, its routes and its hub paths.
type LaidShape = (u8, Vec<Route>, Vec<(usize, HubPath)>);

/// How a shape that parts a fan was laid: a cross, a facing tree, or a shape the score measured.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PartKind {
    Cross,
    Facing,
    Scored,
}

/// A shape that parts a fan, held back until every shape is laid: its kind, its score (a scored one), its bends
/// line by line, its measure (`tree_measure`), its code and its routes and paths.
struct Part {
    kind: PartKind,
    cost: f64,
    count: usize,
    measure: (usize, i64),
    shape: u8,
    routes: Vec<Route>,
    paths: Vec<(usize, HubPath)>,
}

/// The sides of the shared node the members of a fan's routes meet it by: one — the fan is one tree there.
fn hub_sides(routes: &[Route], outgoing: bool) -> usize {
    let mut sides: Vec<Side> = routes.iter().map(|route| if outgoing { route.source_side } else { route.target_side }).collect();
    sides.sort_unstable();
    sides.dedup();
    sides.len()
}

/// The bends and the length of a fan's lines as one drawing: a turn several lines share counted once, and so a
/// piece of the rails they run along together.
fn tree_measure(routes: &[Route]) -> (usize, i64) {
    // A turn: a point where the line changes its way, not a point it runs straight through.
    let mut turns: Vec<(i32, i32)> = routes
        .iter()
        .flat_map(|route| {
            route.points.windows(3).filter(|three| (three[0].0 == three[1].0) != (three[1].0 == three[2].0)).map(|three| three[1])
        })
        .collect();
    turns.sort_unstable();
    turns.dedup();
    // The pieces by their line — horizontal or not, and the coordinate across — as spans along it, merged.
    let mut spans: BTreeMap<(bool, i32), Vec<(i32, i32)>> = BTreeMap::new();
    for route in routes {
        for pair in route.points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let horizontal = y0 == y1;
            let (across, from, to) = if horizontal { (y0, x0.min(x1), x0.max(x1)) } else { (x0, y0.min(y1), y0.max(y1)) };
            spans.entry((horizontal, across)).or_default().push((from, to));
        }
    }
    let mut length = 0i64;
    for mut list in spans.into_values() {
        list.sort_unstable();
        let mut reach: Option<(i32, i32)> = None;
        for (from, to) in list {
            reach = match reach {
                Some((start, end)) if from <= end => Some((start, end.max(to))),
                Some((start, end)) => {
                    length += i64::from(end - start);
                    Some((from, to))
                }
                None => Some((from, to)),
            };
        }
        if let Some((start, end)) = reach {
            length += i64::from(end - start);
        }
    }
    (turns.len(), length)
}

/// The sides of the shared node one tree of a whole fan may take while the fan could part by direction: every side
/// no member's other node lies wholly across from, the fewest bends first — each member's line from the side of its
/// node that bends least (`fewest_bends_between`), summed —, then the side more members lie beyond.
fn whole_tree_sides(graph: &DiagramGraph, slots: &SlotLayout, fan: usize, order: &[usize], counts: &[usize; SIDES]) -> Vec<usize> {
    let data = &graph.fans[fan];
    let outgoing = data.direction == FanDirection::Outgoing;
    let hub = slots.node_boxes[data.common_node];
    let other = |edge: usize| if outgoing { graph.edges[edge].target } else { graph.edges[edge].source };
    let across = |edge: usize, side: Side| {
        let far = slots.node_boxes[other(edge)];
        match OPPOSITE_SIDE[side] {
            RIGHT => far.x0 >= hub.x1,
            LEFT => far.x1 <= hub.x0,
            DOWN => far.y0 >= hub.y1,
            _ => far.y1 <= hub.y0,
        }
    };
    let mut sides: Vec<(usize, std::cmp::Reverse<usize>, Side)> = (0..SIDES)
        .filter(|&side| !order.iter().any(|&edge| across(edge, side)))
        .map(|side| {
            let bound = order.iter().fold(0usize, |sum, &edge| {
                let least = (0..SIDES)
                    .filter_map(|far| {
                        if outgoing {
                            fewest_bends_between(slots, [data.common_node, other(edge)], [side, far])
                        } else {
                            fewest_bends_between(slots, [other(edge), data.common_node], [far, side])
                        }
                    })
                    .min()
                    .unwrap_or(usize::MAX);
                sum.saturating_add(least)
            });
            (bound, std::cmp::Reverse(counts[side]), side)
        })
        .collect();
    sides.sort_unstable();
    sides.into_iter().map(|(_, _, side)| side).collect()
}

/// The fewest bends a fan's parts could take, each member's line to the side of the shared node its direction gives
/// it from the side of its node that bends least (`fewest_bends_between`), summed.
fn parts_bound(graph: &DiagramGraph, slots: &SlotLayout, fan: usize, order: &[usize], directions: &BTreeMap<usize, usize>) -> usize {
    let data = &graph.fans[fan];
    let outgoing = data.direction == FanDirection::Outgoing;
    order.iter().fold(0usize, |sum, &edge| {
        let (side, other) = (directions[&edge], if outgoing { graph.edges[edge].target } else { graph.edges[edge].source });
        let least = (0..SIDES)
            .filter_map(|far| {
                if outgoing {
                    fewest_bends_between(slots, [data.common_node, other], [side, far])
                } else {
                    fewest_bends_between(slots, [other, data.common_node], [far, side])
                }
            })
            .min()
            .unwrap_or(usize::MAX);
        sum.saturating_add(least)
    })
}

/// The attempts of a tree in turn — a code, the nearest end first or not: the cheapest is laid, the others are taken
/// back; first fit — the first that fits stays, unmeasured; else the measuring ends once `fits` of them fit. Returns
/// the shape for the genes and the paths.
#[allow(clippy::too_many_arguments)]
fn shape_attempts(
    router: &mut Router,
    usage: &mut HubUsage,
    single: &SingleRouting,
    fan: usize,
    order: &[usize],
    attempts: &[(u8, bool)],
    first_fit: bool,
    fits: usize,
) -> Option<(u8, Vec<(usize, HubPath)>)> {
    let (graph, genes, settings, hubs) = (single.graph, single.genes, single.settings, single.hubs);
    let hub = graph.fans[fan].common_node;
    let orders = [order.to_vec(), order.iter().rev().copied().collect::<Vec<usize>>()];
    let mark = router.mark();
    let stuck_before = router.stuck.borrow().len();
    let mut best: Option<(f64, u8, Vec<Route>, Vec<(usize, HubPath)>)> = None;
    // Shapes already measured, by the crossings of their routes: another side or order may lay the same lines.
    let mut measured: Vec<Vec<Vec<usize>>> = Vec::new();
    let mut measured_costs: Vec<f64> = Vec::new();
    let outgoing = graph.fans[fan].direction == FanDirection::Outgoing;
    // With `GENETIC_STATS`, a measurement of the search: the kind of every shape that fits, in the order tried, with its
    // cost (`TREE_SHAPE_MEASURES`).
    let metered = stats::enabled() && !first_fit && settings.routing.first_tree_shape;
    let facing = if metered { facing_hub_side(graph, genes, fan) } else { None };
    let mut fitted: Vec<(String, f64)> = Vec::new();
    let mut fitted_count = 0;
    // A fan never falls apart: its members are laid as one tree, or, by `FREE_HUB_SIDE`, as one tree
    // for each side of the shared node their other nodes lie beyond — the one reason a fan may part. The lines one
    // by one are no shape of a fan.
    let directions = direction_sides(graph, &router.slots, fan);
    // The lawful shapes first; when none of them fits — a direction's side shut —, one tree by any other side rather
    // than the lines one by one.
    // The side most members lie beyond, one only: one tree there is lawful too — a fan that stays whole reads as one
    // tree whatever its members' directions, and the score weighs it against the trees by direction —, unless a
    // member lies beyond the side across: its line would run round the shared node to reach the trunk.
    let mut counts = [0usize; SIDES];
    for edge in order {
        counts[directions[edge]] += 1;
    }
    let most = counts.iter().copied().max().unwrap_or(0);
    let majority = (counts.iter().filter(|&&count| count == most).count() == 1 && most < order.len())
        .then(|| counts.iter().position(|&count| count == most))
        .flatten()
        .filter(|&side| counts[OPPOSITE_SIDE[side]] == 0);
    // A fan whose members lie beyond several sides — two direction groups or more — may part, but only where the
    // parts are cheaper than one tree: one tree of the whole fan is lawful on every side of the shared node no member
    // lies wholly across from — its line would run round the shared node to reach the trunk —, the sides by the
    // fewest bends their members' lines can take (`fewest_bends_between`, summed), then by the members beyond them.
    let one_side = order.first().map(|edge| directions[edge]).filter(|&side| order.iter().all(|edge| directions[edge] == side));
    let parted = one_side.is_none();
    let whole_sides: Vec<usize> = if parted { whole_tree_sides(graph, &router.slots, fan, order, &counts) } else { Vec::new() };
    let lawful = |code: u8| {
        let side = code & !(FACING_ENDS | CROSS_ENDS);
        side == FREE_HUB_SIDE
            || (side < FREE_HUB_SIDE
                && (order.iter().all(|edge| directions[edge] == side as usize) || majority == Some(side as usize) || whole_sides.contains(&(side as usize))))
    };
    let last_resort: Vec<(u8, bool)> = (0..SIDES as u8).filter(|&side| !lawful(side)).map(|side| (side, false)).collect();
    // The cross, first: a fan whose members all lie beyond one side of the shared node.
    let mut first_pass: Vec<(u8, bool)> = one_side.map_or_else(Vec::new, |side| vec![(side as u8 + CROSS_ENDS, false), (side as u8 + CROSS_ENDS, true)]);
    // The facing trees: every direction group of two or more members laid by its side of the shared node, each
    // member's far end by the side that faces back across it; a lone member of its direction keeps a free route.
    let group_size = |edge: usize| order.iter().filter(|other| directions[*other] == directions[&edge]).count();
    // A fan that may part tries its whole trees before any part: the first that fits is the search's.
    // Each as a cross first — every member by its side that faces the trunk —, then free at its far end.
    for &side in &whole_sides {
        first_pass.extend([(side as u8 + CROSS_ENDS, false), (side as u8 + CROSS_ENDS, true), (side as u8, false), (side as u8, true)]);
    }
    if order.iter().any(|&edge| group_size(edge) > 1) {
        first_pass.extend([(FREE_HUB_SIDE + FACING_ENDS, false), (FREE_HUB_SIDE + FACING_ENDS, true)]);
    }
    if let Some(side) = majority.filter(|side| !whole_sides.contains(side)) {
        first_pass.extend([(side as u8, false), (side as u8, true)]);
    }
    first_pass.extend(attempts.iter().copied());
    let passes = [first_pass, last_resort];
    // The cross that fits — its bends, shape, routes and paths — and the bends of the cheapest other shape: the cross
    // is laid when it bends less.
    let mut cross_fit: Option<(usize, u8, Vec<Route>, Vec<(usize, HubPath)>)> = None;
    // The facing tree that fits, likewise: laid when it bends less than the cheapest other shape.
    let mut facing_fit: Option<(usize, u8, Vec<Route>, Vec<(usize, HubPath)>)> = None;
    let mut best_bends = usize::MAX;
    let bends = |routes: &[Route]| routes.iter().map(|route| route.points.len().saturating_sub(2)).sum::<usize>();
    // A fan that may part: the shapes that fit and meet the shared node by several sides — its parts —, held back
    // until every shape is laid, and the least measure of the shapes that keep it one tree (`tree_measure`).
    let mut parts: Vec<Part> = Vec::new();
    let mut whole_least: Option<(usize, i64)> = None;
    let split = |routes: &[Route]| parted && hub_sides(routes, outgoing) > 1;
    // The shapes by direction, a fan's parts: `FREE_HUB_SIDE`, its facing tree too.
    let parts_code = |code: u8| parted && code & !(FACING_ENDS | CROSS_ENDS) == FREE_HUB_SIDE;
    // First fit, a fan that may part: the first whole tree that fits and the first parts that fit, the cheaper laid.
    let mut first_whole: Option<LaidShape> = None;
    let mut first_parts: Option<LaidShape> = None;
    // Whether the parts got stuck on a corridor's rails: with more rails they might lay cheaper than the whole tree.
    let mut parts_stuck = false;
    for (pass, &(code, nearest)) in passes.iter().enumerate().flat_map(|(pass, list)| list.iter().map(move |attempt| (pass, attempt))) {
        if pass == 1 && (best.is_some() || parts.iter().any(|part| part.kind == PartKind::Scored) || first_whole.is_some() || first_parts.is_some()) {
            break;
        }
        if first_fit && parted && if parts_code(code) { first_parts.is_some() } else { first_whole.is_some() } {
            continue;
        }
        // No lawful shape fits, and a member got stuck on a corridor's rails while the routing may still take rails:
        // the fan takes rails there rather than turn its back: a fan never turns round its node for want of a rail.
        if pass == 1
            && cross_fit.is_none()
            && facing_fit.is_none()
            && parts.is_empty()
            && router.widen_corridors
            && router.stuck.borrow().get(stuck_before..).is_some_and(|stuck| stuck.iter().any(|(edge, _, _)| order.contains(edge)))
        {
            router.stuck_fans.borrow_mut().push(fan);
            break;
        }
        let last = pass == 1;
        // The hub side, and whether every end is entered by the side that faces it (`FACING_ENDS`) or by the side
        // that faces the trunk (`CROSS_ENDS`).
        let (side, facing_ends, cross) = (code & !(FACING_ENDS | CROSS_ENDS), code & FACING_ENDS != 0, code & CROSS_ENDS != 0);
        // One hub side for every member: lawful only when all of them lie beyond it.
        if side == SEPARATE_LINES || (!last && side < FREE_HUB_SIDE && !lawful(code)) {
            continue;
        }
        // A side of the shared node a member's genes forbid it is no side of its tree.
        let forbidden = order.iter().any(|&edge| {
            let at = if side < FREE_HUB_SIDE { side as usize } else { directions[&edge] };
            genes.avoided_sides.get(&edge).is_some_and(|avoided| if outgoing { &avoided.outgoing } else { &avoided.incoming }.contains(&at))
        });
        if forbidden {
            continue;
        }
        let prices_of = |edge: usize| PathPrices {
            forced_side: Some((hub, if side < FREE_HUB_SIDE { side as usize } else { directions[&edge] })),
            own_step: tree_pull(settings, side),
            frame_factor: single.frame_factor,
        };
        {
            let members = &orders[usize::from(nearest)];
            let shape = if nearest { code + NEAREST_FIRST } else { code };
            let stuck_at = router.stuck.borrow().len();
            let mut paths: Vec<(usize, HubPath)> = Vec::new();
            // By direction side: the port of the shared node the group's first member took — its trunk. The others
            // take it too, one block of ends.
            let mut trunk_ports: BTreeMap<usize, (usize, i32)> = BTreeMap::new();
            for &edge in members {
                // Facing ends: at its far end the line may take only the side opposite the hub side; a cross, the side
                // that faces the trunk.
                let free_facing = facing_ends && side == FREE_HUB_SIDE;
                let ends_side = (cross || (facing_ends && !(free_facing && group_size(edge) < 2))).then(|| {
                    let mut avoided = genes.avoided_sides.get(&edge).cloned().unwrap_or_default();
                    let far_side = if cross {
                        cross_side(graph, &router.slots, hub, edge, outgoing, side as usize)
                    } else if free_facing {
                        OPPOSITE_SIDE[directions[&edge]]
                    } else {
                        OPPOSITE_SIDE[side as usize]
                    };
                    let others: Vec<usize> = (0..SIDES).filter(|&other| other != far_side).collect();
                    if outgoing {
                        avoided.incoming = others;
                    } else {
                        avoided.outgoing = others;
                    }
                    avoided
                });
                let sides = ends_side.as_ref().or(genes.avoided_sides.get(&edge));
                let pin = trunk_ports.get(&directions[&edge]).copied();
                let pinned = pin.map(|pin| {
                    let mut ports = genes.avoided_ports.get(&edge).cloned().unwrap_or_default();
                    if outgoing {
                        ports.source_pin = Some(pin);
                    } else {
                        ports.target_pin = Some(pin);
                    }
                    ports
                });
                let ports = pinned.as_ref().or(genes.avoided_ports.get(&edge));
                let prices = prices_of(edge);
                // The far end joins the implicit bundle of its side there, within the limit of a lone line.
                let shaped = Avoided { sides, ports, extra_ports: true };
                let far = single.far_bundle(router, usage, edge, outgoing, shaped, prices);
                let avoided = far.as_ref().map_or(shaped, |(sides, ports)| Avoided { sides: Some(sides), ports: Some(ports), extra_ports: true });
                // Without the sides and the ports the genes avoid, the trunk's port still holds.
                let fallback = Avoided { ports: pinned.as_ref(), ..Avoided::NONE };
                // A cross and a facing tree hold their far sides: without them they are no cross and no facing tree.
                let fallback = if cross || free_facing { Avoided { sides, ..fallback } } else { fallback };
                let path = route_by_hubs(router, hubs, usage, edge, avoided, false, single.tries, prices)
                    .or_else(|| (avoided != fallback).then(|| route_by_hubs(router, hubs, usage, edge, fallback, false, single.tries, prices))?)
                    .map(|(path, _)| path);
                match path {
                    Some(path) => {
                        if pin.is_none()
                            && let Some(route) = router.routes[edge].as_ref()
                        {
                            let port = &router.slots.ports[if outgoing { route.source_port } else { route.target_port }];
                            trunk_ports.insert(directions[&edge], (port.side, port.offset));
                        }
                        paths.push((edge, path));
                    }
                    None => break,
                }
            }
            if paths.len() < members.len()
                && parts_code(code)
                && router.stuck.borrow().get(stuck_at..).is_some_and(|stuck| stuck.iter().any(|(edge, _, _)| order.contains(edge)))
            {
                parts_stuck = true;
            }
            if paths.len() == members.len() && first_fit {
                // The routes are committed again in the order they were laid — the shape's own, as an inherited tree
                // lays them: the lanes of a port follow the order its lines came in.
                let routes: Vec<Route> = members.iter().filter_map(|&edge| router.routes[edge].clone()).collect();
                let parted_now = parted && split(&routes);
                for (edge, path) in &paths {
                    usage.release(path, router.trunk_group(*edge));
                }
                router.rollback(mark);
                if !parted {
                    best = Some((0.0, shape, routes, paths.clone()));
                    break;
                }
                let slot = if parted_now { &mut first_parts } else { &mut first_whole };
                if slot.is_none() {
                    *slot = Some((shape, routes, paths.clone()));
                }
                continue;
            }
            if paths.len() == members.len() && (cross || (facing_ends && side == FREE_HUB_SIDE)) {
                let routes: Vec<Route> = members.iter().filter_map(|&edge| router.routes[edge].clone()).collect();
                let count = bends(&routes);
                let kind = if cross { PartKind::Cross } else { PartKind::Facing };
                if split(&routes) {
                    parts.push(Part { kind, cost: 0.0, count, measure: tree_measure(&routes), shape, routes, paths: paths.clone() });
                } else {
                    if parted {
                        let measure = tree_measure(&routes);
                        whole_least = Some(whole_least.map_or(measure, |least| least.min(measure)));
                    }
                    let fit = if cross { &mut cross_fit } else { &mut facing_fit };
                    if fit.as_ref().is_none_or(|(least, ..)| count < *least) {
                        *fit = Some((count, shape, routes, paths.clone()));
                    }
                }
            } else if paths.len() == members.len() {
                let lines: Vec<Vec<usize>> = order
                    .iter()
                    .map(|&edge| router.routes[edge].as_ref().map_or_else(Vec::new, |route| route.crossings.clone()))
                    .collect();
                let cost = match measured.iter().position(|other| *other == lines) {
                    Some(at) => measured_costs[at],
                    None => {
                        let cost = score_routing(genes, router, &settings.score).bound();
                        let routes: Vec<Route> = members.iter().filter_map(|&edge| router.routes[edge].clone()).collect();
                        if split(&routes) {
                            let (count, measure) = (bends(&routes), tree_measure(&routes));
                            parts.push(Part { kind: PartKind::Scored, cost, count, measure, shape, routes, paths: paths.clone() });
                        } else {
                            if parted {
                                let measure = tree_measure(&routes);
                        whole_least = Some(whole_least.map_or(measure, |least| least.min(measure)));
                            }
                            if best.as_ref().is_none_or(|(least, _, _, _)| cost < *least) {
                                best_bends = bends(&routes);
                                best = Some((cost, shape, routes, paths.clone()));
                            }
                        }
                        measured.push(lines);
                        measured_costs.push(cost);
                        cost
                    }
                };
                if metered {
                    fitted.push((shape_kind(shape, facing), cost));
                }
            }
            let fitted_now = paths.len() == members.len();
            for (edge, path) in &paths {
                usage.release(path, router.trunk_group(*edge));
            }
            router.rollback(mark);
            fitted_count += usize::from(fitted_now);
            if fitted_count >= fits {
                break;
            }
        }
    }
    router.end_journal();
    if metered {
        let least = fitted.iter().map(|(_, cost)| *cost).fold(f64::INFINITY, f64::min);
        let shapes: Vec<String> = fitted
            .iter()
            .map(|(kind, cost)| if *cost <= least + ROUNDING { format!("{kind}*") } else { kind.clone() })
            .collect();
        let fan_kind = if genes.is_fan_loose(fan) { "loose" } else { "tree" };
        let key = format!("{fan_kind}: {}", if shapes.is_empty() { "none fits".to_string() } else { shapes.join(", ") });
        *TREE_SHAPE_MEASURES.lock().expect("the measures are not poisoned").entry(key).or_default() += 1;
    }
    // The parts of a fan are laid only where they are cheaper than every tree of the whole fan that fits — fewer
    // bends, then a shorter length, a piece or a turn its lines share counted once —, or where no such tree fits.
    // First fit: the parts where they are cheaper than the whole tree.
    if let Some(whole) = &first_whole {
        whole_least = Some(tree_measure(&whole.1));
    }
    let parts_fit = !parts.is_empty() || first_parts.is_some();
    match (first_whole, first_parts) {
        (Some(whole), Some(cut)) => {
            let (shape, routes, paths) = if tree_measure(&cut.1) < tree_measure(&whole.1) { cut } else { whole };
            best = Some((0.0, shape, routes, paths));
        }
        (Some((shape, routes, paths)), None) | (None, Some((shape, routes, paths))) => best = Some((0.0, shape, routes, paths)),
        (None, None) => {}
    }
    // Parts that got stuck on a corridor's rails while the routing may still take rails, none of them laid: where
    // their lines could bend less than the whole tree that fits (`parts_bound`), the corridor takes rails and the fan
    // is laid again — a fan is never kept whole for want of a rail its parts would take.
    if parts_stuck
        && !parts_fit
        && router.widen_corridors
        && whole_least.is_some_and(|(least, _)| parts_bound(graph, &router.slots, fan, order, &directions) < least)
    {
        router.stuck_fans.borrow_mut().push(fan);
        return None;
    }
    // Parts cheaper than every whole tree outrank the whole trees: only they are weighed, by the score as before.
    if parts.iter().any(|part| whole_least.is_some_and(|least| part.measure < least)) {
        (best, best_bends, cross_fit, facing_fit) = (None, usize::MAX, None, None);
    }
    for part in parts {
        if whole_least.is_some_and(|least| part.measure >= least) {
            continue;
        }
        match part.kind {
            PartKind::Scored => {
                if best.as_ref().is_none_or(|(least, _, _, _)| part.cost < *least) {
                    best_bends = part.count;
                    best = Some((part.cost, part.shape, part.routes, part.paths));
                }
            }
            kind => {
                let fit = if kind == PartKind::Cross { &mut cross_fit } else { &mut facing_fit };
                if fit.as_ref().is_none_or(|(least, ..)| part.count < *least) {
                    *fit = Some((part.count, part.shape, part.routes, part.paths));
                }
            }
        }
    }
    // The cross, then the facing tree, is laid where it fits and bends less than the cheapest other shape, or where
    // nothing else fits.
    let (_, shape, routes, paths) = match (cross_fit, facing_fit) {
        (Some((count, shape, routes, paths)), _) if best.is_none() || count < best_bends => (0.0, shape, routes, paths),
        (_, Some((count, shape, routes, paths))) if best.is_none() || count < best_bends => (0.0, shape, routes, paths),
        _ => best?,
    };
    for route in routes {
        router.commit(route);
    }
    for (edge, path) in &paths {
        usage.occupy(path, router.trunk_group(*edge));
    }
    Some((shape, paths))
}

/// With `GENETIC_STATS`: the measurements of tree shapes in the search — a tree whose genes keep no shape that fits —, by
/// the kinds of the shapes that fit in the order tried, the cheapest starred: how often each order would lay the
/// cheapest first.
pub static TREE_SHAPE_MEASURES: std::sync::Mutex<BTreeMap<String, usize>> = std::sync::Mutex::new(BTreeMap::new());

/// The measurements of tree shapes since the last take, emptied.
pub fn take_tree_shape_measures() -> BTreeMap<String, usize> {
    std::mem::take(&mut *TREE_SHAPE_MEASURES.lock().expect("the measures are not poisoned"))
}

/// The kind of a tree shape for the measurements: its hub side — the side facing the ends, another side, any side, the
/// lines one by one —, every end entered by the side facing back, the nearest end first.
fn shape_kind(shape: u8, facing: Option<u8>) -> String {
    let side = shape & !(NEAREST_FIRST | FACING_ENDS);
    let name = match side {
        SEPARATE_LINES => "separate",
        FREE_HUB_SIDE => "free",
        _ if Some(side) == facing => "facing",
        _ => "side",
    };
    let ends = if shape & FACING_ENDS != 0 { "+ends" } else { "" };
    let near = if shape & NEAREST_FIRST != 0 { " near" } else { "" };
    format!("{name}{ends}{near}")
}

/// Relation over the hub graph: path, rail placement; an edge without room is closed and the next path is searched.
/// Returns the path and the router's price of the route laid: its rails and its two ports.
#[allow(clippy::too_many_arguments)]
fn route_by_hubs(
    router: &mut Router,
    hubs: &HubGraph,
    usage: &mut HubUsage,
    edge: usize,
    avoided: Avoided,
    own_trunk: bool,
    tries: usize,
    prices: PathPrices,
) -> Option<(HubPath, f64)> {
    let data = &router.graph().edges[edge];
    let target = HubTarget::Node(data.target);
    let request = HubRequest { edge, start_node: data.source, outgoing: true, target, avoided, own_trunk, prices };
    let (path, Realized::Route(route, rails)) = laid(router, hubs, usage, &request, End::Port, tries)? else {
        return None;
    };
    let price = rails + router.port_cost(route.source_port, edge, true) + router.port_cost(route.target_port, edge, false);
    usage.occupy(&path, router.trunk_group(edge));
    router.commit(route);
    Some((path, price))
}

/// The best hub path of a request, placed on rails: an edge without room is closed and the next path is searched,
/// `tries` times at most. Returns the path with its placement; None when no path is left or no room is found.
fn laid(
    router: &Router,
    hubs: &HubGraph,
    usage: &HubUsage,
    request: &HubRequest,
    end: End,
    tries: usize,
) -> Option<(HubPath, Realized)> {
    let mut closed = HashSet::default();
    let mut found = None;
    for _ in 0..tries.max(1) {
        let Some(path) = find_hub_path(router, hubs, usage, request, &closed) else { break };
        // A band's path along a full edge: its corridor takes the band's rails before the band is laid.
        if router.widen_corridors && router.graph().band(request.edge).is_some() {
            let group = router.graph().trunk_group(request.edge);
            let full: Vec<(usize, usize)> = path
                .steps
                .windows(2)
                .filter(|pair| pair[0].0 != pair[1].0)
                .map(|pair| (pair[0].0, pair[1].1))
                .filter(|&(hub, direction)| !usage.open_for(hubs, hub, direction, group))
                .collect();
            if !full.is_empty() {
                closed.extend(full);
                break;
            }
        }
        match realize(router, hubs, &path, request.edge, end, request.prices.own_step) {
            Realized::Closed(Some(step)) if closed.insert(step) => {}
            // A path of one piece that found no rail names no piece: its steps are where it got stuck.
            Realized::Closed(None) if closed.is_empty() => {
                let moves: Vec<(usize, usize)> = path.steps.windows(2).filter(|pair| pair[0].0 != pair[1].0).map(|pair| (pair[0].0, pair[1].1)).collect();
                closed.extend(if moves.is_empty() { path.steps.clone() } else { moves });
                break;
            }
            Realized::Closed(_) => break,
            placed => {
                found = Some((path, placed));
                break;
            }
        }
    }
    // A corridor is never full to a band: a way found only after a piece found no room on a corridor's rails
    // goes round what more rails would let through. While the routing may still take rails, the band is stuck there.
    if router.widen_corridors && router.graph().band(request.edge).is_some() && found.is_some() && closed.iter().any(|&(hub, _)| hub != CLOSED_PORT) {
        found = None;
    }
    // A relation that found no room: the steps where its pieces got stuck name the corridors that take a rail.
    if found.is_none() && !closed.is_empty() {
        let mut steps: Vec<(usize, usize)> = closed.into_iter().filter(|&(hub, _)| hub != CLOSED_PORT).collect();
        steps.sort_unstable();
        router.stuck.borrow_mut().extend(steps.into_iter().map(|(hub, direction)| (request.edge, hub, direction)));
    }
    found
}

/// A closed hub step `(CLOSED_PORT, port)` closes a port, not a hub edge: the lanes of that port found no room with the
/// relation among them (`Router::lanes_refuse`).
const CLOSED_PORT: usize = usize::MAX;

/// Best hub path. `closed` — edges where rail placement already found no room, and closed ports (`CLOSED_PORT`).
fn find_hub_path(
    router: &Router,
    graph: &HubGraph,
    usage: &HubUsage,
    request: &HubRequest,
    closed: &HashSet<(usize, usize)>,
) -> Option<HubPath> {
    PATH_SCRATCH.with_borrow_mut(|scratch| {
        let found = search_hub_path(scratch, router, graph, usage, request, closed);
        scratch.clean();
        found
    })
}

/// A state of the path search reached from none: a start state; and a state with no start port yet.
const NO_STATE: u32 = u32::MAX;

/// The arrays of a path search, one set per thread, reused by every search on it: a search grows them to its states
/// and writes the states it reaches, and `clean` puts those back — the costs at infinity, the parents and start ports
/// at `NO_STATE` — so the next search finds them as a fresh one would, without filling or allocating them anew.
#[derive(Default)]
struct PathScratch {
    best: Vec<f64>,
    parent: Vec<u32>,
    start_port: Vec<u32>,
    /// The states the search under way wrote.
    written: Vec<usize>,
    heap: BinaryHeap<Entry>,
    /// The frames each hub stands inside, one bit each.
    hub_sides: Vec<u64>,
}

impl PathScratch {
    /// Room for this many states, the new ones clean.
    fn grow(&mut self, states: usize) {
        if self.best.len() < states {
            self.best.resize(states, f64::INFINITY);
            self.parent.resize(states, NO_STATE);
            self.start_port.resize(states, NO_STATE);
        }
    }

    /// The states the search wrote made clean again, the heap emptied.
    fn clean(&mut self) {
        for &state in &self.written {
            self.best[state] = f64::INFINITY;
            self.parent[state] = NO_STATE;
            self.start_port[state] = NO_STATE;
        }
        self.written.clear();
        self.heap.clear();
    }
}

thread_local! {
    static PATH_SCRATCH: RefCell<PathScratch> = RefCell::new(PathScratch::default());
}

/// The search of `find_hub_path` on the clean arrays of `scratch`.
fn search_hub_path(
    scratch: &mut PathScratch,
    router: &Router,
    graph: &HubGraph,
    usage: &HubUsage,
    request: &HubRequest,
    closed: &HashSet<(usize, usize)>,
) -> Option<HubPath> {
    scratch.grow(graph.hub_count() * SIDES * (BENDS + 1));
    let PathScratch { best, parent, start_port, written, heap, hub_sides } = scratch;
    let slots = &router.slots;
    let edge = request.edge;
    let avoided = request.avoided.sides;
    // Lines of one fan of several looks hold the hub edges as one group: they share the fan's port and trunk.
    let group = router.trunk_group(edge);
    let importance = router.importance(edge);
    let (parameters, prices) = (router.parameters(), &router.parameters().score);
    // A band's steps and turns cost more than a line's, as in the score.
    let (band_length, band_bend) = (prices.length_factor(router.graph(), edge), prices.bend_factor(router.graph(), edge));
    let step_cost = prices.costs.length * band_length * importance;
    // Bend number `made + 1` costs as in the score.
    let bend_cost = |made: usize| prices.turn(made) * band_bend * importance;
    let distance = |a: (i32, i32), b: (i32, i32)| ((a.0 - b.0).abs() + (a.1 - b.1).abs()) as f64;
    // A step outside the grid costs as in the score, per rail, on the free rail of its band that keeps most of it inside.
    let outside_cost = prices.costs.grid_outside * importance;
    let outside = |hub: usize, direction: usize| -> f64 {
        if outside_cost > 0.0 { graph.outside_grid(hub, direction) * outside_cost } else { 0.0 }
    };

    // A step on an edge the own group holds costs `own_step` of a step: a fan tree draws its later lines onto its
    // trunk. The estimate of the remaining path takes the same share, so it stays a lower bound.
    let own_step = request.prices.own_step;
    let pulled = own_step != NO_PULL;
    let heuristic_share = own_step.min(1.0);
    // Frames the relation need not cross, as the score reads them: authored frames that hold both of its ends or
    // neither, and that no other relation of its declared fan must cross (`DiagramGraph::fan_crosses`). A hub stands on the side of the ends — inside such a frame when the ends are, outside when they are
    // not — when a line through it can keep there on some rail of its two bands, and on the other side otherwise; a
    // port, on the side of its node. Where an end's line turns at its side hub, it keeps the port's line and a
    // straight piece from the port, so that hub is read on those rails. A step between hubs on two sides of a frame
    // crosses its border and pays `frame_crossing` × `frame_factor`.
    let frame_cost = request.prices.frame_factor * prices.costs.frame_crossing * importance;
    let frames: Vec<(&crate::slots::FrameRect, bool)> = if frame_cost > 0.0 {
        let graph_data = router.graph();
        let data = &graph_data.edges[edge];
        let (source_chain, target_chain) =
            (&graph_data.nodes[data.source].container_chain, &graph_data.nodes[data.target].container_chain);
        slots
            .frame_rects
            .iter()
            .filter(|frame| graph_data.containers[frame.container].area.is_none())
            .filter(|frame| source_chain.contains(&frame.container) == target_chain.contains(&frame.container))
            // A frame its own fan's trunk crosses: the relation enters it to join that trunk, unpriced.
            .filter(|frame| !graph_data.fan_crosses(edge, frame.container))
            .map(|frame| (frame, source_chain.contains(&frame.container)))
            .take(PRICED_FRAMES_MAX)
            .collect()
    } else {
        Vec::new()
    };
    let end_sides: u64 = frames
        .iter()
        .enumerate()
        .fold(0, |sides, (index, &(_, ends_inside))| if ends_inside { sides | 1 << index } else { sides });
    // The frames a line on these rails — inclusive ranges across and down — stands inside, one bit each.
    let sides_of = |across: (i32, i32), down: (i32, i32)| -> u64 {
        let within = |(first, last): (i32, i32), low: f64, high: f64| {
            first.max(low.floor() as i32 + 1) <= last.min(high.ceil() as i32 - 1)
        };
        let beyond = |(first, last): (i32, i32), low: f64, high: f64| (first as f64) < low || (last as f64) > high;
        frames.iter().enumerate().fold(0u64, |sides, (index, &(frame, ends_inside))| {
            let inside = if ends_inside {
                within(across, frame.x0, frame.x1) && within(down, frame.y0, frame.y1)
            } else {
                !(beyond(across, frame.x0, frame.x1) || beyond(down, frame.y0, frame.y1))
            };
            if inside { sides | 1 << index } else { sides }
        })
    };
    hub_sides.clear();
    if !frames.is_empty() {
        hub_sides.extend((0..graph.hub_count()).map(|hub| {
            let (i, j) = graph.position(hub);
            let (across, down) = (graph.vertical[i], graph.horizontal[j]);
            sides_of((across.from, across.to), (down.from, down.to))
        }));
    }
    let hub_sides = &*hub_sides;
    let hub_side = |hub: usize| -> u64 { hub_sides.get(hub).copied().unwrap_or(0) };
    let frames_crossed = |from: u64, to: u64| -> f64 {
        if frames.is_empty() { 0.0 } else { (from ^ to).count_ones() as f64 * frame_cost }
    };
    // The leg of a port: from its node to the rails its line may turn on at the side hub, then on to the hub.
    let port_leg = |port: usize, hub: usize| -> f64 {
        if frames.is_empty() {
            return 0.0;
        }
        let port = &slots.ports[port];
        let (i, j) = graph.position(hub);
        let (across, down) = (graph.vertical[i], graph.horizontal[j]);
        let straight = parameters.port_straight;
        let (turn_across, turn_down) = match port.side {
            RIGHT => ((across.from.max(port.x + straight), across.to), (port.y, port.y)),
            LEFT => ((across.from, across.to.min(port.x - straight)), (port.y, port.y)),
            DOWN => ((port.x, port.x), (down.from.max(port.y + straight), down.to)),
            _ => ((port.x, port.x), (down.from, down.to.min(port.y - straight))),
        };
        // A band too narrow for the straight piece: the line turns further on.
        let turn = if turn_across.0 <= turn_across.1 && turn_down.0 <= turn_down.1 {
            sides_of(turn_across, turn_down)
        } else {
            hub_side(hub)
        };
        frames_crossed(end_sides, turn) + frames_crossed(turn, hub_side(hub))
    };

    let line_group = router.line_group(edge);
    let open_ports = |node: usize, outgoing: bool| -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        for side_ports in &slots.ports_by_node[node] {
            for &port in side_ports {
                let side = slots.ports[port].side;
                if request.prices.forced_side.is_some_and(|(forced_node, forced)| forced_node == node && forced != side) {
                    continue;
                }
                let side_avoided = avoided.is_some_and(|avoided| {
                    if outgoing {
                        avoided.outgoing.contains(&side)
                    } else {
                        avoided.incoming.contains(&side)
                    }
                });
                // A pinned end takes its one port: any other is avoided.
                let port_avoided = (slots.ports[port].extra && !request.avoided.extra_ports)
                    || request.avoided.ports.is_some_and(|avoided| {
                        let pin = if outgoing { avoided.source_pin } else { avoided.target_pin };
                        if outgoing { &avoided.source } else { &avoided.target }.contains(&slots.ports[port].offset)
                            || pin.is_some_and(|pin| pin != (side, slots.ports[port].offset))
                    });
                let open = router.port_is_open(port) || (request.own_trunk && router.port_is_open_to(port, group));
                // A pair port opens only beside its partner in use.
                let unpaired = slots.ports[port].partner.is_some_and(|partner| router.port_uses[partner].is_empty());
                if side_avoided || port_avoided || !open || unpaired || router.port_in_foreign_zone(port, line_group) || closed.contains(&(CLOSED_PORT, port)) {
                    continue;
                }
                let cost = router.port_cost(port, edge, outgoing);
                if cost.is_finite() {
                    out.push((port, cost));
                }
            }
        }
        out
    };
    let starts = open_ports(request.start_node, request.outgoing);
    // The open ports of the target with their prices and the hubs their lines turn at.
    let goals: Vec<(usize, f64, usize)> = match &request.target {
        HubTarget::Node(node) => {
            open_ports(*node, false).into_iter().map(|(port, cost)| (port, cost, graph.port_hub(&slots.ports[port]))).collect()
        }
        HubTarget::Hubs(_) => Vec::new(),
    };
    if starts.is_empty() || (goals.is_empty() && matches!(request.target, HubTarget::Node(_))) {
        return None;
    }
    // Heuristic: distance to the nearest target hub; it never exceeds the remaining path cost.
    let goal_hubs: Vec<(i32, i32)> = match &request.target {
        HubTarget::Node(node) => {
            // The side hubs, then the hubs of the extra ports of a side beside the node.
            let mut hubs: Vec<usize> = (0..SIDES).map(|side| graph.side_hub(*node, side)).collect();
            for &(_, _, hub) in &goals {
                if !hubs.contains(&hub) {
                    hubs.push(hub);
                }
            }
            hubs.into_iter().map(|hub| graph.center(hub)).collect()
        }
        HubTarget::Hubs(hubs) => hubs.iter().map(|&hub| graph.center(hub)).collect(),
    };
    let heuristic = |hub: usize| -> f64 {
        let center = graph.center(hub);
        let estimate = goal_hubs
            .iter()
            .map(|&goal| distance(center, goal))
            .fold(f64::INFINITY, f64::min)
            * step_cost;
        if pulled { estimate * heuristic_share } else { estimate }
    };
    // State: hub, arrival direction and bends made so far (capped), so bends grow in price as in the score.
    const BENDS: usize = 8;
    let encode = |hub: usize, direction: usize, bends: usize| (hub * SIDES + direction) * (BENDS + 1) + bends.min(BENDS);
    let decode = |state: usize| (state / (SIDES * (BENDS + 1)), (state / (BENDS + 1)) % SIDES, state % (BENDS + 1));
    // The cheapest cost of every state, the state it was reached from — `NONE` for a start state — and the start port
    // of its path: the clean arrays of the scratch, grown to `hub_count × SIDES × (BENDS + 1)` states above; every
    // state written is remembered for `PathScratch::clean`.
    const NONE: u32 = NO_STATE;
    // Every start port by the start state it opens, with its price: one state keeps the cheapest, and a straight line
    // may need another one on the goal's line.
    let mut start_options: HashMap<usize, Vec<(usize, f64)>> = HashMap::default();
    for &(port, cost) in &starts {
        let side = slots.ports[port].side;
        let hub = graph.port_hub(&slots.ports[port]);
        let state = encode(hub, side, 0);
        let port_point = (slots.ports[port].x, slots.ports[port].y);
        let total = cost
            + distance(port_point, graph.center(hub)) * step_cost
            + port_leg(port, hub);
        start_options.entry(state).or_default().push((port, total));
        if total < best[state] {
            best[state] = total;
            start_port[state] = port as u32;
            written.push(state);
            heap.push(Entry {
                cost: total + heuristic(hub),
                state,
            });
        }
    }
    // The cheapest goal: its total, its state, its port and, for a straight line, a start port other than the state's.
    let mut found: Option<(f64, usize, Option<usize>)> = None;
    let mut found_start: Option<usize> = None;
    while let Some(Entry { cost: key, state }) = heap.pop() {
        let cost = best[state];
        let (hub, direction, bends) = decode(state);
        if key > cost + heuristic(hub) + ROUNDING {
            continue;
        }
        if found.is_some_and(|(best_total, _, _)| key >= best_total) {
            break;
        }
        // Trunk target: a hub at the spine, with any arrival direction.
        if let HubTarget::Hubs(hubs) = &request.target
            && hubs.contains(&hub)
            && found.is_none_or(|(best_total, _, _)| cost < best_total)
        {
            found = Some((cost, state, None));
            found_start = None;
        }
        // Target: a hub on the target's side; the last step enters the node straight or with a bend, never backwards.
        for &(port, port_cost, port_hub) in &goals {
            if port_hub != hub {
                continue;
            }
            let side = slots.ports[port].side;
            let inward = OPPOSITE_SIDE[side];
            // A path without a bend is one straight piece: it reaches the port only on the start port's line. Middle
            // ports that a straight path joins stand on one line; an extra port may not.
            let (start, goal) = (&slots.ports[start_port[state] as usize], &slots.ports[port]);
            let on_line = |start: &crate::slots::Port| if side_axis(side) == Axis::Down { start.x == goal.x } else { start.y == goal.y };
            let mut start_instead = None;
            let mut cost = cost;
            if direction == inward && bends == 0 && (start.extra || goal.extra) && !on_line(start) {
                // A straight line from another port of the same start hub on the goal's line, at its own price.
                let mut root = state;
                while parent[root] != NONE {
                    root = parent[root] as usize;
                }
                let other = start_options.get(&root).and_then(|options| {
                    options
                        .iter()
                        .filter(|&&(other, _)| on_line(&slots.ports[other]))
                        .min_by(|first, second| first.1.total_cmp(&second.1))
                });
                let Some(&(other, other_total)) = other else {
                    continue;
                };
                cost += other_total - best[root];
                start_instead = Some(other);
            }
            let extra = if direction == inward {
                0.0
            } else if direction != side {
                bend_cost(bends)
            } else {
                continue;
            };
            let port_point = (slots.ports[port].x, slots.ports[port].y);
            let total = cost
                + extra
                + port_cost
                + distance(graph.center(hub), port_point) * step_cost
                + port_leg(port, hub);
            if found.is_none_or(|(best_total, _, _)| total < best_total) {
                found = Some((total, state, Some(port)));
                found_start = start_instead;
            }
        }
        for turn in 0..3 {
            let next_direction = match turn {
                0 => direction,
                1 => (direction + 1) % SIDES,
                _ => (direction + SIDES - 1) % SIDES,
            };
            let Some(next) = graph.neighbour(hub, next_direction) else {
                continue;
            };
            // A full edge is closed to another group — but while the routing may still take rails a corridor is never
            // full to a band: the step stays open, and a path that takes it widens the corridor (`laid`).
            let widens = router.widen_corridors && router.graph().band(request.edge).is_some();
            if closed.contains(&(hub, next_direction)) || (!widens && !usage.open_for(graph, hub, next_direction, group)) {
                continue;
            }
            let turned = next_direction != direction;
            let next_state = encode(next, next_direction, bends + turned as usize);
            let length = distance(graph.center(hub), graph.center(next)) * step_cost;
            let length = if pulled && usage.holds(hub, next_direction, group) { length * own_step } else { length };
            let total = cost
                + length
                + if turned { bend_cost(bends) } else { 0.0 }
                + outside(hub, next_direction)
                + frames_crossed(hub_side(hub), hub_side(next));
            if total < best[next_state] {
                best[next_state] = total;
                parent[next_state] = state as u32;
                start_port[next_state] = start_port[state];
                written.push(next_state);
                heap.push(Entry {
                    cost: total + heuristic(next),
                    state: next_state,
                });
            }
        }
        // A turn in place: at a hub a goal port hangs on, the path turns without a step — a jog inside the hub,
        // as a branch that forks off its trunk into a port beside it needs; priced as a bend. Not twice in a row: a
        // second turn would turn back. A step the rails closed there closes the turn too.
        let turned_here = parent[state] != NONE && decode(parent[state] as usize).0 == hub;
        if !turned_here && goals.iter().any(|&(_, _, port_hub)| port_hub == hub) {
            for next_direction in [(direction + 1) % SIDES, (direction + SIDES - 1) % SIDES] {
                if closed.contains(&(hub, next_direction)) {
                    continue;
                }
                let next_state = encode(hub, next_direction, bends + 1);
                let total = cost + bend_cost(bends);
                if total < best[next_state] {
                    best[next_state] = total;
                    parent[next_state] = state as u32;
                    start_port[next_state] = start_port[state];
                    written.push(next_state);
                    heap.push(Entry {
                        cost: total + heuristic(hub),
                        state: next_state,
                    });
                }
            }
        }
    }
    let (_, goal_state, target_port) = found?;
    let source_port = found_start.unwrap_or(start_port[goal_state] as usize);
    let mut steps = Vec::new();
    let mut state = goal_state as u32;
    while state != NONE {
        let (hub, direction, _) = decode(state as usize);
        steps.push((hub, direction));
        state = parent[state as usize];
    }
    steps.reverse();
    let key = |port: usize| {
        let port = &slots.ports[port];
        (port.node, port.side, port.offset)
    };
    Some(HubPath {
        source_port,
        target_port,
        source_key: key(source_port),
        target_key: target_port.map(key),
        steps,
    })
}

/// `own_step` — the share of a rail a step along a segment the relation's own group already holds costs: below 1 inside
/// a fan routed as one tree, which draws a later line onto the tree's trunk; 1 elsewhere.
fn realize(
    router: &Router,
    hubs: &HubGraph,
    path: &HubPath,
    edge: usize,
    end: End,
    own_step: f64,
) -> Realized {
    let slots = &router.slots;
    let source = &slots.ports[path.source_port];
    let (parameters, prices) = (router.parameters(), &router.parameters().score);
    let spine = match end {
        End::Port => None,
        End::Spine(goal) => {
            let vertical = goal.x0 == goal.x1;
            Some(Spine {
                vertical,
                line: if vertical { goal.x0 } else { goal.y0 },
                span: if vertical {
                    (goal.y0, goal.y1)
                } else {
                    (goal.x0, goal.x1)
                },
                goal,
            })
        }
    };
    let target = match (&spine, path.target_port) {
        (None, Some(port)) => Some(&slots.ports[port]),
        (None, None) => return Realized::Closed(None),
        _ => None,
    };
    // A fan trunk is checked with its port at both ends: the shared exit and shared entry are its own.
    let context = RouteContext {
        edge,
        group: router.line_group(edge),
        source_port: path.source_port,
        target_port: path.target_port.unwrap_or(path.source_port),
        importance: router.importance(edge),
        reach: router.band(edge).map_or(0, |band| band.reach),
    };
    // A band's steps and turns cost more than a line's, as in the score.
    let (band_length, band_bend) = (prices.length_factor(router.graph(), edge), prices.bend_factor(router.graph(), edge));
    // The last piece of a band holds its whole head.
    let band_head = router.band(edge).map_or(0, |band| band.head);
    let (source_piece, target_piece) = (router.end_piece(edge, false), router.end_piece(edge, true));

    // Directions in a row: port exit, hub steps, port entry; equal ones merge into pieces.
    let fixed_coordinate =
        |x: i32, y: i32, direction: usize| if side_axis(direction) == Axis::Right { y } else { x };
    let mut runs: Vec<Run> = vec![Run {
        direction: source.side,
        first_step: None,
        candidates: vec![fixed_coordinate(source.x, source.y, source.side)],
        lane: (0, 0),
    }];
    for pair in path.steps.windows(2) {
        let (from, (_, direction)) = (pair[0].0, pair[1]);
        let last = runs.last_mut().expect("a piece exists");
        if last.direction == direction {
            last.first_step.get_or_insert((from, direction));
            continue;
        }
        let lane = hubs.lane_of_step(from, direction);
        runs.push(Run {
            direction,
            first_step: Some((from, direction)),
            candidates: lane_candidates(lane.from, lane.to),
            lane: (lane.from, lane.to),
        });
    }
    let mut target_point = None;
    if let Some(target) = target {
        let inward = OPPOSITE_SIDE[target.side];
        let coordinate = fixed_coordinate(target.x, target.y, inward);
        let last = runs.last_mut().expect("a piece exists");
        if last.direction == inward {
            // The last piece enters the port: its rail is the port line; for a single piece it is set by the exit.
            if runs.len() > 1 {
                runs.last_mut().expect("a piece exists").candidates = vec![coordinate];
            } else if runs[0].candidates[0] != coordinate {
                return Realized::Closed(first_step_of(path));
            }
        } else {
            runs.push(Run {
                direction: inward,
                first_step: None,
                candidates: vec![coordinate],
                lane: (0, 0),
            });
        }
        target_point = Some((target.x, target.y));
    }
    if let Some(spine) = &spine {
        // A last piece along the spine runs on its line; one across it meets the spine within its span.
        let last = runs.last_mut().expect("a piece exists");
        let along = (side_axis(last.direction) == Axis::Down) == spine.vertical;
        let count = runs.len();
        let last = runs.last_mut().expect("a piece exists");
        last.candidates.retain(|&rail| {
            if along {
                rail == spine.line
            } else {
                rail >= spine.span.0 && rail <= spine.span.1
            }
        });
        if along && count > 1 && last.candidates.is_empty() {
            last.candidates = vec![spine.line];
        }
        if last.candidates.is_empty() {
            return Realized::Closed(last.first_step.or(first_step_of(path)));
        }
    }
    let count = runs.len();
    // Edge closed when a piece fails: for the first, the first step from the source side hub;
    // for the last, the last step into the hub at the target (the path will approach the port differently); for a middle one, its first step.
    let closing = |run: usize| -> Option<(usize, usize)> {
        if run == 0 {
            return first_step_of(path);
        }
        if run == count - 1 {
            return last_step_of(path);
        }
        runs[run]
            .first_step
            .or_else(|| runs.iter().find_map(|run| run.first_step))
    };

    let point = |run: usize, coordinate: i32, next_coordinate: i32| -> (i32, i32) {
        // Turn between piece `run` and the next one.
        if side_axis(runs[run].direction) == Axis::Right {
            (next_coordinate, coordinate)
        } else {
            (coordinate, next_coordinate)
        }
    };
    let width = slots.width;
    let at = |(x, y): (i32, i32)| y as usize * width + x as usize;
    let inside =
        |(x, y): (i32, i32)| x >= 0 && y >= 0 && x < slots.width as i32 && y < slots.height as i32;
    // End of the last piece: target port or meeting the spine.
    let final_point = |start: (i32, i32), coordinate: i32| -> Option<(i32, i32)> {
        if let Some(point) = target_point {
            return Some(point);
        }
        let spine = spine.as_ref().expect("spine");
        let direction = runs[count - 1].direction;
        let along = (side_axis(direction) == Axis::Down) == spine.vertical;
        let meeting = if !along {
            if spine.vertical {
                (spine.line, coordinate)
            } else {
                (coordinate, spine.line)
            }
        } else {
            // Along the spine: the first span point in travel order; the piece starts outside the span.
            let along_start = if spine.vertical { start.1 } else { start.0 };
            if along_start >= spine.span.0 && along_start <= spine.span.1 {
                return None;
            }
            let entry = if side_step(direction) > 0 {
                spine.span.0
            } else {
                spine.span.1
            };
            if spine.vertical {
                (spine.line, entry)
            } else {
                (entry, spine.line)
            }
        };
        if !inside(meeting) || !(spine.goal.allowed)(at(meeting)) {
            return None;
        }
        if !along && slots.flags[at(meeting)] & (HORIZONTAL_FRAME_BAND | VERTICAL_FRAME_BAND) != 0 {
            return None;
        }
        Some(meeting)
    };
    let outside_priced = slots.grid_outline.is_some() && prices.costs.grid_outside > 0.0;
    // Costs along a piece rail: segments of one rail differ only in their ends, so the step and crossing
    // at every line point are checked by the router once. The sum runs in the same order as the pass.
    let line_costs: RefCell<HashMap<(usize, i32), LineCosts>> = RefCell::new(HashMap::default());
    let turn_costs: RefCell<HashMap<(usize, (i32, i32)), Option<f64>>> =
        RefCell::new(HashMap::default());
    // Segment of piece `run` from start to end: direction, length, steps and crossings by the router's rules.
    let segment_cost = |run: usize, start: (i32, i32), end: (i32, i32)| -> Option<f64> {
        let direction = runs[run].direction;
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let length = dx.abs() + dy.abs();
        if (dx.signum(), dy.signum()) != (STEP_X[direction], STEP_Y[direction]) {
            return None;
        }
        // An end piece holds the straight piece of its port, or the branch of a strict fan its label needs.
        let at_target = run == count - 1 && target_point.is_some();
        let shortest = match (run == 0, at_target) {
            (true, true) => source_piece.max(target_piece),
            (true, false) => source_piece,
            (false, true) => target_piece,
            (false, false) => parameters.min_run,
        };
        let shortest = if run == count - 1 && target_point.is_some() { shortest.max(band_head) } else { shortest };
        if length < shortest || !inside(end) {
            return None;
        }
        // A line point is the coordinate along the piece direction; a rail is the cross coordinate.
        let horizontal = side_axis(direction) == Axis::Right;
        let (rail, from) = if horizontal {
            (start.1, start.0)
        } else {
            (start.0, start.1)
        };
        let delta = side_step(direction);
        let slot = |along: i32| {
            if horizontal {
                at((along, rail))
            } else {
                at((rail, along))
            }
        };
        let mut memo = line_costs.borrow_mut();
        let line = memo.entry((run, rail)).or_insert_with(|| {
            let size = if horizontal { slots.width } else { slots.height };
            LineCosts {
                steps: vec![None; size],
                crossings: vec![None; size],
            }
        });
        let mut cost = 0.0;
        let mut along = from;
        for _ in 0..length {
            let next = along + delta;
            // Step from `along` to `next`: forbidden — None. An allowed occupied step is the trunk of the own fan or
            // a line of another relation of the same port: it costs a rail like any step, a step on the own group's
            // segment `own_step` of a rail.
            let step = *line.steps[along as usize].get_or_insert_with(|| {
                let (a, b) = (slot(along), slot(next));
                router.step_allowed(&context, a, b).then(|| {
                    let length = match router.step_owner(a, b) {
                        0 => prices.costs.length,
                        owner if owner == context.group => own_step,
                        _ => 1.0,
                    };
                    // A step outside the grid costs as in the score, per rail.
                    let outside = if outside_priced {
                        let point = |along: i32| if horizontal { (along, rail) } else { (rail, along) };
                        slots.outside_grid(point(along), point(next)) * prices.costs.grid_outside
                    } else {
                        0.0
                    };
                    (length * band_length + outside) * context.importance
                })
            });
            cost += step?;
            // Inner crossings of the segment; the end is a turn or the path end, checked by the caller.
            if slot(next) != at(end) {
                let crossing = *line.crossings[next as usize].get_or_insert_with(|| {
                    let free_port = if router.on_free_port_piece(&context, slot(next)) { FREE_PORT_PIECE_PRICE } else { 0.0 };
                    router.crossing_cost(&context, slot(along), slot(next), slot(next + delta)).map(|cost| cost + free_port)
                });
                cost += crossing?;
            }
            along = next;
        }
        Some(cost)
    };
    let turn_cost_uncached = |run: usize, corner: (i32, i32)| -> Option<f64> {
        let (arrive, leave) = (runs[run].direction, runs[run + 1].direction);
        let before = (corner.0 - STEP_X[arrive], corner.1 - STEP_Y[arrive]);
        let after = (corner.0 + STEP_X[leave], corner.1 + STEP_Y[leave]);
        if !inside(after) {
            return None;
        }
        let cost = router.crossing_cost(&context, at(before), at(corner), at(after))?;
        let cost = if router.on_free_port_piece(&context, at(corner)) { cost + FREE_PORT_PIECE_PRICE } else { cost };
        // The turn after piece `run` is bend number run + 1: its cost grows as in the score.
        Some(cost + prices.turn(run) * band_bend * context.importance)
    };
    // A turn depends only on the point: for a middle piece it repeats for every rail of the previous one.
    let turn_cost = |run: usize, corner: (i32, i32)| -> Option<f64> {
        if let Some(&cost) = turn_costs.borrow().get(&(run, corner)) {
            return cost;
        }
        let cost = turn_cost_uncached(run, corner);
        turn_costs.borrow_mut().insert((run, corner), cost);
        cost
    };
    // A relation that splits at its source: it shares the exit of its port with other labelled relations, and its
    // label found no place on the piece of its own.
    let split_at_source = spine.is_none() && router.split_at_source.contains(&edge);
    // "Left edge": the piece nearer to the side the next one turns to. The first turn of a relation that splits at
    // its source and goes on the way it left: nearer to the side the path comes from. A path that turns back keeps
    // the first rule: its own piece lies on the near side of the turn.
    // A member of a fan tree with a trunk offset (`Laying::trunk_offsets`): its turn onto the trunk — the last turn,
    // into the shared node, of a fan into it; the first, out of it, of a fan out of it — stands at least that many
    // rails from the members' side of its corridor. The tree's pull draws every member onto the nearest rail allowed,
    // one trunk; a corridor too narrow for the offset gives its farthest rail.
    let trunk_offset = if spine.is_none() { router.trunk_offsets.get(&edge).copied() } else { None };
    let preference = |run: usize, coordinate: i32| -> f64 {
        if run == 0 || run == count - 1 {
            return 0.0;
        }
        let (from, to) = runs[run].lane;
        if let Some((offset_rails, into_hub)) = trunk_offset
            && count >= 3
            && run == if into_hub { count - 2 } else { 1 }
        {
            // The way the shared node lies from the turn.
            let toward_hub = if into_hub { runs[run + 1].direction } else { (runs[0].direction + 2) % 4 };
            let from_members = if toward_hub == 0 || toward_hub == 1 { coordinate - from } else { to - coordinate };
            if from_members < offset_rails {
                return TRUNK_OFFSET_PRICE * f64::from(offset_rails - from_members);
            }
        }
        if run == 1 && split_at_source && runs[2].direction == runs[0].direction {
            let previous = runs[0].direction;
            let offset = if previous == 0 || previous == 1 {
                coordinate - from
            } else {
                to - coordinate
            };
            return offset as f64 * EDGE_PREFERENCE;
        }
        let next = runs[run + 1].direction;
        let offset = if next == 0 || next == 1 {
            to - coordinate
        } else {
            coordinate - from
        };
        offset as f64 * EDGE_PREFERENCE
    };
    let source_point = (source.x, source.y);

    let (points, price) = if count == 1 {
        let Some(end) = final_point(source_point, runs[0].candidates[0]) else {
            return Realized::Closed(closing(0));
        };
        let Some(price) = segment_cost(0, source_point, end) else {
            return Realized::Closed(closing(0));
        };
        (vec![source_point, end], price)
    } else {
        // Layer t: (rail of piece t, rail of piece t + 1) → cost of segments 0..=t and the rail of piece t − 1.
        // BTreeMap, not HashMap: on equal cost the same variant wins in every run.
        let mut layers: Vec<BTreeMap<(i32, i32), (f64, i32)>> = Vec::with_capacity(count);
        let mut first = BTreeMap::new();
        let c0 = runs[0].candidates[0];
        for &c1 in &runs[1].candidates {
            let corner = point(0, c0, c1);
            let cost = segment_cost(0, source_point, corner)
                .and_then(|cost| Some(cost + turn_cost(0, corner)? + preference(1, c1)));
            if let Some(cost) = cost {
                first.insert((c0, c1), (cost, i32::MIN));
            }
        }
        if first.is_empty() {
            // The port's own line taken before the corridor's nearest rail: another port of the side may lead out, so
            // that port is closed, not the corridor.
            let direction = runs[0].direction;
            let nearest = runs[1].candidates.iter().map(|&c1| {
                let corner = point(0, c0, c1);
                (corner.0 - source_point.0).abs() + (corner.1 - source_point.1).abs()
            });
            let taken = nearest.min().is_some_and(|nearest| {
                (0..nearest).any(|step| {
                    let a = (source_point.0 + STEP_X[direction] * step, source_point.1 + STEP_Y[direction] * step);
                    let b = (a.0 + STEP_X[direction], a.1 + STEP_Y[direction]);
                    inside(b) && !router.step_allowed(&context, at(a), at(b))
                })
            });
            if taken && router.graph().band(edge).is_some() {
                return Realized::Closed(Some((CLOSED_PORT, path.source_port)));
            }
            return Realized::Closed(closing(0));
        }
        layers.push(first);
        for run in 1..count - 1 {
            let mut layer: BTreeMap<(i32, i32), (f64, i32)> = BTreeMap::new();
            for (&(previous, current), &(cost, _)) in &layers[run - 1] {
                let start = point(run - 1, previous, current);
                for &next in &runs[run + 1].candidates {
                    let end = point(run, current, next);
                    let Some(added) = segment_cost(run, start, end)
                        .and_then(|added| Some(added + turn_cost(run, end)?))
                    else {
                        continue;
                    };
                    let total = cost + added + preference(run + 1, next);
                    let slot = layer
                        .entry((current, next))
                        .or_insert((f64::INFINITY, previous));
                    if total < slot.0 {
                        *slot = (total, previous);
                    }
                }
            }
            if layer.is_empty() {
                return Realized::Closed(closing(run));
            }
            layers.push(layer);
        }
        let mut best: Option<(f64, (i32, i32), (i32, i32))> = None;
        for (&(previous, current), &(cost, _)) in &layers[count - 2] {
            let start = point(count - 2, previous, current);
            let Some(end) = final_point(start, current) else {
                continue;
            };
            if let Some(added) = segment_cost(count - 1, start, end) {
                let total = cost + added;
                if best.is_none_or(|(best_total, _, _)| total < best_total) {
                    best = Some((total, (previous, current), end));
                }
            }
        }
        let Some((price, (mut previous, mut current), end)) = best else {
            return Realized::Closed(closing(count - 1));
        };
        // Piece rails from the end to the start.
        let mut coordinates = vec![0; count];
        coordinates[count - 1] = current;
        for run in (1..count).rev() {
            coordinates[run - 1] = previous;
            let (_, before) = layers[run - 1][&(previous, current)];
            current = previous;
            previous = before;
        }
        let mut points = vec![source_point];
        for run in 0..count - 1 {
            points.push(point(run, coordinates[run], coordinates[run + 1]));
        }
        points.push(end);
        (points, price)
    };
    let crossings = polyline_crossings(&points, width);
    // The free ports' price chooses among the rails of the pieces alone: the price of the route is its own.
    let price = price - FREE_PORT_PIECE_PRICE * crossings.iter().filter(|&&crossing| router.on_free_port_piece(&context, crossing)).count() as f64;
    let Some(target_port) = path.target_port.filter(|_| spine.is_none()) else {
        return Realized::Trunk(path.source_port, crossings);
    };
    let route = router.make_route(edge, path.source_port, target_port, crossings);
    match router
        .adopt(&route)
        .filter(|route| router.compatible(route) && router.runs_long_enough(route))
    {
        Some(route) => Realized::Route(route, price),
        // The lanes of a port of the route find no room with it among them: that port is closed to the relation.
        None => match [target_port, path.source_port].into_iter().find(|&port| router.lanes_refuse(&route, port)) {
            Some(port) => Realized::Closed(Some((CLOSED_PORT, port))),
            None => Realized::Closed(first_step_of(path)),
        },
    }
}

/// Bands of one axis: a corridor before each column (row), the column interior, a corridor at the edge.
fn lanes(starts: &[i32], node_size: i32, extent: i32) -> Vec<Lane> {
    let mut out = Vec::with_capacity(starts.len() * 2 + 1);
    let mut corridor_from = 0;
    for &start in starts {
        out.push(Lane {
            from: corridor_from,
            to: start - 1,
        });
        out.push(Lane {
            from: start + 1,
            to: start + node_size - 1,
        });
        corridor_from = start + node_size + 1;
    }
    out.push(Lane {
        from: corridor_from,
        to: extent - 1,
    });
    out
}

fn last_step_of(path: &HubPath) -> Option<(usize, usize)> {
    let steps = &path.steps;
    (steps.len() >= 2).then(|| (steps[steps.len() - 2].0, steps[steps.len() - 1].1))
}

fn first_step_of(path: &HubPath) -> Option<(usize, usize)> {
    path.steps
        .get(1)
        .map(|&(_, direction)| (path.steps[0].0, direction))
}

/// Band rails by closeness to the middle, at most MAX_CANDIDATES.
fn lane_candidates(from: i32, to: i32) -> Vec<i32> {
    let mut rails: Vec<i32> = (from..=to).collect();
    let middle = (from + to) as f64 / 2.0;
    rails.sort_by(|a, b| {
        (*a as f64 - middle)
            .abs()
            .total_cmp(&(*b as f64 - middle).abs())
    });
    rails.truncate(MAX_CANDIDATES);
    rails
}

/// The fewest bends an orthogonal line can make out of `sides[0]` of `nodes[0]` into `sides[1]` of `nodes[1]`, by the
/// ports of those sides alone, obstacles aside: a lower bound that spares laying routes that cannot bend less.
/// None — a side without a port.
fn fewest_bends_between(slots: &SlotLayout, nodes: [usize; 2], sides: [Side; 2]) -> Option<usize> {
    const STRAIGHT: usize = 0;
    const CORNER: usize = 1;
    const ZIGZAG: usize = 2;
    const DETOUR: usize = 3;
    const BACK: usize = 4;
    let unit = |side: Side| match side {
        RIGHT => (1, 0),
        DOWN => (0, 1),
        LEFT => (-1, 0),
        _ => (0, -1),
    };
    // The line leaves the first port along its side and arrives at the second against its side.
    let (out, arrive) = (unit(sides[0]), unit(OPPOSITE_SIDE[sides[1]]));
    let ends = |end: usize| slots.ports_by_node.get(nodes[end]).map(|by_side| by_side[sides[end]].as_slice()).unwrap_or_default();
    let (froms, tos) = (ends(0), ends(1));
    froms
        .iter()
        .flat_map(|&from| tos.iter().map(move |&to| (&slots.ports[from], &slots.ports[to])))
        .map(|(from, to)| {
            let delta = (to.x - from.x, to.y - from.y);
            let along = |way: (i32, i32)| way.0 * delta.0 + way.1 * delta.1;
            let aligned = out.0 * delta.1 - out.1 * delta.0 == 0;
            if out == arrive {
                if along(out) > 0 { if aligned { STRAIGHT } else { ZIGZAG } } else { BACK }
            } else if out == (-arrive.0, -arrive.1) {
                if aligned { BACK } else { ZIGZAG }
            } else if along(out) > 0 && along(arrive) > 0 {
                CORNER
            } else {
                DETOUR
            }
        })
        .min()
}

