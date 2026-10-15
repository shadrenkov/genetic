//! Rail grid occupancy by routes and the rules a finished route must obey to be laid. Routes are
//! built by hub_paths and rails; this module marks the grid with them (commit, release), checks them (adopt,
//! compatible, step_allowed, crossing_cost), assembles a fan block along the trunk from hub_paths and aligns
//! forks of a shared segment.
//!
//! Hard rules: a segment belongs to one group (a fan is one group); turns only at a free
//! crossing; passing straight through a foreign turn is forbidden (touching); along a frame border — no,
//! across — yes, without turning; through nodes, frame titles and foreign straight port pieces — no.
//!
//! Shared port: relations leaving one port may run a shared segment from the port
//! to a fork; relations entering one port — from a merge to the port. Once split, a relation does not return to
//! the shared path; once merged, it does not leave it. Entry and exit at one port are forbidden.
//! A segment remembers the exit port and entry port of its routes (port index + 1).

use crate::graph::DiagramGraph;
use crate::grid::{BLOCKED, HORIZONTAL_FRAME_BAND, RailGrid, STEP_X, STEP_Y, VERTICAL_FRAME_BAND};
use crate::settings::{ScoreSettings, ScoreCosts};
use crate::sizes::RailSizes;
use std::collections::{HashMap, HashSet};

const FRAME_BANDS: u8 = HORIZONTAL_FRAME_BAND | VERTICAL_FRAME_BAND;

/// Routed relation: end ports, crossings in order and bends.
#[derive(Debug, Clone)]
pub struct Route {
    pub edge: usize,
    pub group: u32,
    pub source_port: usize,
    pub target_port: usize,
    /// Node, side and offset of a port: they carry a route onto another grid.
    pub source_port_key: (usize, usize, i32),
    pub target_port_key: (usize, usize, i32),
    pub source_side: usize,
    pub target_side: usize,
    pub crossings: Vec<usize>,
    /// Bends: start, turns, end — in rails.
    pub points: Vec<(i32, i32)>,
    pub bends: usize,
    pub length: usize,
}

/// Fork on neighbouring rails: the relation going straight turns at `bend`, and its neighbour at fork `fork`.
#[derive(Debug, Clone, Copy)]
pub struct OffsetSplit {
    pub straight_edge: usize,
    pub turning_edge: usize,
    pub fork: (i32, i32),
    pub bend: (i32, i32),
    /// Shared exit of the source port; otherwise the shared entry of the target port.
    pub from_source: bool,
}

/// Relation whose segments are checked during rail placement: group, end ports and importance.
#[derive(Debug, Clone, Copy)]
pub struct RouteContext {
    pub group: u32,
    pub source_port: usize,
    pub target_port: usize,
    pub importance: f64,
}

/// Fan trunk goal: the spine is a rectangle in crossings (a line segment) plus the allowed meeting points.
pub struct TrunkGoal<'g> {
    pub edge: usize,
    pub common_node: usize,
    pub outgoing: bool,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub allowed: &'g dyn Fn(usize) -> bool,
}

/// Port use by a relation: group and direction.
#[derive(Debug, Clone, Copy)]
pub struct PortUse {
    pub edge: usize,
    pub group: u32,
    pub outgoing: bool,
}

/// Router numbers collected from settings.
#[derive(Debug, Clone)]
pub struct RouterParameters {
    /// The router prices a route with the score costs: length, bends with growth, crossings, arrows, shared ports.
    pub costs: ScoreCosts,
    pub bend_progression: f64,
    pub soft_bends: usize,
    pub primary_multiplier: f64,
    pub secondary_multiplier: f64,
    pub port_straight: i32,
    pub min_run: i32,
    /// A junction is counted among lines of several groups even when they leave one node or enter one node.
    pub junction_of_one_node: bool,
}

impl RouterParameters {
    pub fn new(
        score: &ScoreSettings,
        sizes: &RailSizes,
    ) -> RouterParameters {
        RouterParameters {
            costs: score.costs.clone(),
            bend_progression: score.bend_progression,
            soft_bends: score.soft_bends,
            primary_multiplier: score.primary_multiplier,
            secondary_multiplier: score.secondary_multiplier,
            port_straight: sizes.port_straight,
            min_run: sizes.min_run,
            junction_of_one_node: score.junction_of_one_node,
        }
    }
}

/// Grid occupancy by routes.
#[derive(Clone)]
struct Occupancy {
    horizontal_owner: Vec<u32>,
    vertical_owner: Vec<u32>,
    horizontal_count: Vec<u16>,
    vertical_count: Vec<u16>,
    horizontal_exit_port: Vec<u32>,
    vertical_exit_port: Vec<u32>,
    horizontal_entry_port: Vec<u32>,
    vertical_entry_port: Vec<u32>,
    /// Group passing a crossing horizontally, vertically or turning at it.
    straight_horizontal: Vec<u32>,
    straight_vertical: Vec<u32>,
    turning: Vec<u32>,
    straight_horizontal_count: Vec<u16>,
    straight_vertical_count: Vec<u16>,
    turning_count: Vec<u16>,
    /// Straight piece of an occupied port: port index + 1.
    stub_port: Vec<u32>,
    stub_count: Vec<u16>,
}

impl Occupancy {
    fn new(size: usize) -> Occupancy {
        Occupancy {
            horizontal_owner: vec![0; size],
            vertical_owner: vec![0; size],
            horizontal_count: vec![0; size],
            vertical_count: vec![0; size],
            horizontal_exit_port: vec![0; size],
            vertical_exit_port: vec![0; size],
            horizontal_entry_port: vec![0; size],
            vertical_entry_port: vec![0; size],
            straight_horizontal: vec![0; size],
            straight_vertical: vec![0; size],
            turning: vec![0; size],
            straight_horizontal_count: vec![0; size],
            straight_vertical_count: vec![0; size],
            turning_count: vec![0; size],
            stub_port: vec![0; size],
            stub_count: vec![0; size],
        }
    }
}

pub struct Router<'a> {
    graph: &'a DiagramGraph,
    pub grid: RailGrid,
    parameters: &'a RouterParameters,
    occupancy: Occupancy,
    pub port_uses: Vec<Vec<PortUse>>,
    pub routes: Vec<Option<Route>>,
    /// Relations whose first turn takes the rail nearer to the source: see `routing.split_at_source`.
    pub split_at_source: HashSet<usize>,
}

impl<'a> Router<'a> {
    pub fn new(
        graph: &'a DiagramGraph,
        grid: RailGrid,
        parameters: &'a RouterParameters,
    ) -> Router<'a> {
        Router {
            graph,
            occupancy: Occupancy::new(grid.crossing_count()),
            port_uses: vec![Vec::new(); grid.ports.len()],
            routes: vec![None; graph.edges.len()],
            grid,
            parameters,
            split_at_source: HashSet::new(),
        }
    }

    /// Number of routes on the horizontal and vertical segment starting at a crossing.
    pub fn segment_route_count(&self, segment: usize, horizontal: bool) -> u16 {
        if horizontal {
            self.occupancy.horizontal_count[segment]
        } else {
            self.occupancy.vertical_count[segment]
        }
    }

    /// Groups passing a crossing horizontally and vertically.
    pub fn straight_groups_at(&self, crossing: usize) -> (u32, u32) {
        (
            self.occupancy.straight_horizontal[crossing],
            self.occupancy.straight_vertical[crossing],
        )
    }

    pub(crate) fn graph(&self) -> &'a DiagramGraph {
        self.graph
    }

    pub(crate) fn parameters(&self) -> &'a RouterParameters {
        self.parameters
    }

    pub(crate) fn importance(&self, edge: usize) -> f64 {
        if self.graph.edges[edge].primary {
            self.parameters.primary_multiplier
        } else {
            self.parameters.secondary_multiplier
        }
    }

    /// Port cost for a relation: the arrow of the entry side, a port shared with a foreign group.
    pub(crate) fn port_cost(&self, port_id: usize, edge: usize, outgoing: bool) -> f64 {
        let port = &self.grid.ports[port_id];
        let graph_edge = &self.graph.edges[edge];
        let mut cost = 0.0;
        // The entry side fixes the last segment, so the arrow costs of the score are paid here: the line enters
        // against the side's outward direction.
        // As in the score, the arrow costs only when it disagrees with where the target stands: an arrow pointing towards
        // the target is free, entering it from the far side costs.
        let source_box = self.grid.node_boxes[graph_edge.source];
        let target_box = self.grid.node_boxes[graph_edge.target];
        let along_x = (target_box.x0 + target_box.x1) - (source_box.x0 + source_box.x1);
        // As in the score, boxes stand level when the middle row of one lies among the rows of the other.
        let rows = |node_box: &crate::grid::NodeBox| {
            let (first, last) = (self.grid.row_of(node_box.y0 as i32), self.grid.row_of(node_box.y1 as i32));
            (first, first + (last - first) / 2, last)
        };
        let ((source_first, source_middle, source_last), (target_first, target_middle, target_last)) =
            (rows(&source_box), rows(&target_box));
        let level = (target_first..=target_last).contains(&source_middle)
            || (source_first..=source_last).contains(&target_middle);
        let along_y = if level { 0.0 } else { (target_box.y0 + target_box.y1) - (source_box.y0 + source_box.y1) };
        let (arrow_x, arrow_y) = (-STEP_X[port.side], -STEP_Y[port.side]);
        let expected = (arrow_x > 0 && along_x > 1e-9)
            || (arrow_y > 0 && along_y > 1e-9)
            || (arrow_x < 0 && along_x < -1e-9)
            || (arrow_y < 0 && along_y < -1e-9);
        if !outgoing && !expected {
            let costs = &self.parameters.costs;
            cost += (if arrow_x < 0 { costs.arrow_left } else { 0.0 }
                + if arrow_y < 0 { costs.arrow_up } else { 0.0 }
                + if arrow_y > 0 { costs.arrow_down } else { 0.0 })
                * self.importance(edge);
        }
        for port_use in &self.port_uses[port_id] {
            if port_use.group == graph_edge.group {
                continue;
            }
            // Entry and exit at one port are forbidden. Several exits or entries share the port at a cost, a higher
            // one for relations of the same pair of nodes: lines going together would read as one relation.
            if port_use.outgoing != outgoing {
                return f64::INFINITY;
            }
            cost += if self.graph.same_node_pair(edge, port_use.edge) {
                self.parameters.costs.parallel_shared_port
            } else {
                self.parameters.costs.shared_port
            };
        }
        cost
    }

    /// Port is available: its straight piece is free of foreign routes and foreign straight pieces.
    pub(crate) fn port_is_open(&self, port_id: usize) -> bool {
        let port = &self.grid.ports[port_id];
        for &crossing in &port.stub {
            let stub_port = self.occupancy.stub_port[crossing];
            if stub_port != 0 && stub_port != port_id as u32 + 1 {
                return false;
            }
            let occupied = self.occupancy.straight_horizontal[crossing] != 0
                || self.occupancy.straight_vertical[crossing] != 0
                || self.occupancy.turning[crossing] != 0;
            // A route that itself uses this port may pass through the straight piece.
            if occupied && self.port_uses[port_id].is_empty() {
                return false;
            }
        }
        true
    }

    /// Port is available to a group: its straight piece holds no foreign route and no straight piece of a port
    /// that foreign relations use.
    pub(crate) fn port_is_open_to(&self, port_id: usize, group: u32) -> bool {
        self.grid.ports[port_id].stub.iter().all(|&crossing| {
            let stub_port = self.occupancy.stub_port[crossing];
            // The straight piece of a port across the corridor may end in the same crossing: the fan's own port.
            let own_port = stub_port != 0
                && self.port_uses[stub_port as usize - 1].iter().all(|port_use| port_use.group == group);
            (stub_port == 0 || stub_port == port_id as u32 + 1 || own_port) && !self.foreign_route_at(crossing, group)
        })
    }

    /// Foreign route at a crossing.
    pub(crate) fn foreign_route_at(&self, crossing: usize, group: u32) -> bool {
        let occupancy = &self.occupancy;
        [
            occupancy.straight_horizontal[crossing],
            occupancy.straight_vertical[crossing],
            occupancy.turning[crossing],
        ]
        .iter()
        .any(|&owner| owner != 0 && owner != group)
    }

    /// Fan block in one operation: trunk from the shared node to the spine, spine along the targets, branches into
    /// target ports on side facing_side. find_trunk finds the trunk over hubs. Success — all fan
    /// relations occupy the grid; failure — nothing is occupied.
    pub fn route_fan_block(
        &mut self,
        fan: usize,
        facing_side: usize,
        spine_offset: i32,
        node_width: i32,
        node_height: i32,
        find_trunk: &dyn Fn(&Router, &TrunkGoal) -> Option<(usize, Vec<usize>)>,
    ) -> bool {
        let graph = self.graph;
        let fan_data = &graph.fans[fan];
        let outgoing = fan_data.direction == crate::graph::FanDirection::Outgoing;
        let edge_of_member: HashMap<usize, usize> = fan_data
            .edges
            .iter()
            .map(|&edge| {
                (
                    if outgoing {
                        graph.edges[edge].target
                    } else {
                        graph.edges[edge].source
                    },
                    edge,
                )
            })
            .collect();
        let side_length = if facing_side == 1 || facing_side == 3 {
            node_width
        } else {
            node_height
        };
        // Each target's port on side facing_side: the middle of the side or the first available one.
        let mut member_ports: Vec<(usize, (i32, i32), usize)> = Vec::new();
        for &member in &fan_data.members {
            let ports = &self.grid.ports_by_node[member][facing_side];
            let chosen = ports
                .iter()
                .copied()
                .find(|&port| self.grid.ports[port].offset * 2 == side_length)
                .or_else(|| ports.first().copied());
            match chosen {
                Some(port) if self.port_is_open(port) => {
                    let port_data = &self.grid.ports[port];
                    member_ports.push((port, (port_data.x, port_data.y), port_data.node));
                }
                _ => return false,
            }
        }
        let spine: Vec<(i32, i32)> = member_ports
            .iter()
            .map(|&(_, (x, y), _)| {
                (
                    x + STEP_X[facing_side] * spine_offset,
                    y + STEP_Y[facing_side] * spine_offset,
                )
            })
            .collect();
        let x0 = spine.iter().map(|point| point.0).min().expect("there are targets");
        let x1 = spine.iter().map(|point| point.0).max().expect("there are targets");
        let y0 = spine.iter().map(|point| point.1).min().expect("there are targets");
        let y1 = spine.iter().map(|point| point.1).max().expect("there are targets");
        let grid_width = self.grid.width;
        if x0 < 0 || y0 < 0 || x1 >= grid_width as i32 || y1 >= self.grid.height as i32 {
            return false;
        }
        let vertical_spine = x0 == x1;
        let min_run = self.parameters.min_run;
        // The trunk meets the spine no closer than min_run to the branches, otherwise a segment is too short.
        let meeting_point_allowed = |crossing: usize| {
            let (x, y) = (
                (crossing % grid_width) as i32,
                (crossing / grid_width) as i32,
            );
            spine.iter().all(|&(spine_x, spine_y)| {
                let distance = if vertical_spine {
                    (y - spine_y).abs()
                } else {
                    (x - spine_x).abs()
                };
                distance == 0 || distance >= min_run
            })
        };
        let found = find_trunk(
            self,
            &TrunkGoal {
                edge: fan_data.edges[0],
                common_node: fan_data.common_node,
                outgoing,
                x0,
                y0,
                x1,
                y1,
                allowed: &meeting_point_allowed,
            },
        );
        let Some((trunk_port, trunk)) = found else {
            return false;
        };
        let meeting = *trunk.last().expect("trunk is not empty");
        let meeting_point = ((meeting % grid_width) as i32, (meeting / grid_width) as i32);
        let mut made = Vec::new();
        for (index, &(port_id, port_point, member)) in member_ports.iter().enumerate() {
            let mut crossings = trunk.clone();
            crossings.extend(straight_line_crossings(
                meeting_point,
                spine[index],
                grid_width,
            ));
            crossings.extend(straight_line_crossings(
                spine[index],
                port_point,
                grid_width,
            ));
            crossings.dedup();
            let edge = edge_of_member[&member];
            let route = if outgoing {
                self.make_route(edge, trunk_port, port_id, crossings)
            } else {
                crossings.reverse();
                self.make_route(edge, port_id, trunk_port, crossings)
            };
            let legal = self
                .adopt(&route)
                .filter(|adopted| self.compatible(adopted) && self.runs_long_enough(adopted));
            let Some(legal) = legal else {
                for &edge in &made {
                    self.release(edge);
                }
                return false;
            };
            made.push(legal.edge);
            self.commit(legal);
        }
        true
    }

    /// Forks on neighbouring rails: relations of one port run a shared segment, one turns off it, and the other
    /// goes on and turns in the same cell. The same at a shared entry, counting from the target port.
    pub fn offset_splits(&self) -> Vec<OffsetSplit> {
        let routes: Vec<&Route> = self.routes.iter().flatten().collect();
        let mut splits = Vec::new();
        for (index, first) in routes.iter().enumerate() {
            for second in &routes[index + 1..] {
                if first.source_port == second.source_port
                    && let Some(split) = self.offset_split(first, second, true)
                {
                    splits.push(split);
                }
                if first.target_port == second.target_port
                    && let Some(split) = self.offset_split(first, second, false)
                {
                    splits.push(split);
                }
            }
        }
        splits
    }

    /// Pairs of relations with a fork on neighbouring rails.
    pub fn misaligned_splits(&self) -> Vec<(usize, usize)> {
        self.offset_splits()
            .iter()
            .map(|split| (split.straight_edge, split.turning_edge))
            .collect()
    }

    /// Fork of two paths from a shared port (from_source) or into a shared port: the one going straight turns
    /// in the same cell as the fork.
    fn offset_split(
        &self,
        first: &Route,
        second: &Route,
        from_source: bool,
    ) -> Option<OffsetSplit> {
        let ordered = |route: &Route| -> Vec<usize> {
            if from_source {
                route.crossings.clone()
            } else {
                route.crossings.iter().rev().copied().collect()
            }
        };
        let paths = [ordered(first), ordered(second)];
        let common = paths[0]
            .iter()
            .zip(&paths[1])
            .take_while(|(a, b)| a == b)
            .count();
        if common < 2 || common >= paths[0].len() || common >= paths[1].len() {
            return None;
        }
        let fork = paths[0][common - 1];
        let step = fork as i64 - paths[0][common - 2] as i64;
        let (fork_x, fork_y) = self.grid.crossing_position(fork);
        for (straight, path) in paths.iter().enumerate() {
            if path[common] as i64 - fork as i64 != step {
                continue;
            }
            let mut last = common;
            while last + 1 < path.len() && path[last + 1] as i64 - path[last] as i64 == step {
                last += 1;
            }
            if last + 1 >= path.len() {
                continue;
            }
            let (bend_x, bend_y) = self.grid.crossing_position(path[last]);
            let same_cell = if step.abs() == 1 {
                self.grid.column_of(bend_x) == self.grid.column_of(fork_x)
            } else {
                self.grid.row_of(bend_y) == self.grid.row_of(fork_y)
            };
            if same_cell {
                let edges = [first.edge, second.edge];
                return Some(OffsetSplit {
                    straight_edge: edges[straight],
                    turning_edge: edges[1 - straight],
                    fork: (fork_x, fork_y),
                    bend: (bend_x, bend_y),
                    from_source,
                });
            }
        }
        None
    }

    /// Moves route bend `at` onto line `through` together with the cross segment: the segment after the bend
    /// (towards the target) when from_source, before the bend otherwise. Success — the route is valid and occupied; failure — the old
    /// route stays in place.
    pub fn slide_bend(
        &mut self,
        edge: usize,
        at: (i32, i32),
        through: (i32, i32),
        from_source: bool,
    ) -> bool {
        let Some(old) = self.routes[edge].clone() else {
            return false;
        };
        let mut points = old.points.clone();
        let Some(index) = points.iter().position(|&point| point == at) else {
            return false;
        };
        let partner = if from_source {
            index + 1
        } else {
            index.wrapping_sub(1)
        };
        // Route ends are ports: they do not move.
        if index == 0 || index + 1 >= points.len() || partner == 0 || partner + 1 >= points.len() {
            return false;
        }
        let along_x = at.1 == through.1;
        for moved in [index, partner] {
            if along_x {
                points[moved].0 = through.0;
            } else {
                points[moved].1 = through.1;
            }
        }
        // Neighbouring segments do not vanish or change direction.
        let keeps_direction = |a: usize, b: usize| {
            let before = (
                (old.points[b].0 - old.points[a].0).signum(),
                (old.points[b].1 - old.points[a].1).signum(),
            );
            let after = (
                (points[b].0 - points[a].0).signum(),
                (points[b].1 - points[a].1).signum(),
            );
            after != (0, 0) && after == before
        };
        let (low, high) = (index.min(partner), index.max(partner));
        if !keeps_direction(low - 1, low) || !keeps_direction(high, high + 1) {
            return false;
        }
        let width = self.grid.width;
        let mut crossings = vec![points[0].1 as usize * width + points[0].0 as usize];
        for pair in points.windows(2) {
            crossings.extend(straight_line_crossings(pair[0], pair[1], width));
        }
        let route = Route {
            bends: points.len() - 2,
            length: crossings.len() - 1,
            crossings,
            points,
            ..old.clone()
        };
        // Check before release: the relation's own old route is its own group and does not interfere; a failure is handled
        // without rebuilding occupancy.
        let valid = |router: &Router, route: &Route| {
            router
                .adopt(route)
                .filter(|route| router.compatible(route) && router.runs_long_enough(route))
        };
        if valid(self, &route).is_none() {
            return false;
        }
        self.release(edge);
        match self
            .adopt(&route)
            .filter(|route| self.compatible(route) && self.runs_long_enough(route))
        {
            Some(route) => {
                self.commit(route);
                true
            }
            None => {
                self.commit(old);
                false
            }
        }
    }

    /// Route segments obey the rules: inner ones at least min_run, end ones the straight port piece.
    pub(crate) fn runs_long_enough(&self, route: &Route) -> bool {
        let points = &route.points;
        if points.len() <= 2 {
            return true;
        }
        (0..points.len() - 1).all(|index| {
            let length = (points[index + 1].0 - points[index].0).abs()
                + (points[index + 1].1 - points[index].1).abs();
            let at_end = index == 0 || index == points.len() - 2;
            length
                >= if at_end {
                    self.parameters.port_straight
                } else {
                    self.parameters.min_run
                }
        })
    }

    pub(crate) fn make_route(
        &self,
        edge: usize,
        source_port: usize,
        target_port: usize,
        crossings: Vec<usize>,
    ) -> Route {
        let grid = &self.grid;
        let positions: Vec<(i32, i32)> = crossings
            .iter()
            .map(|&crossing| grid.crossing_position(crossing))
            .collect();
        let mut points = vec![positions[0]];
        for index in 1..positions.len().saturating_sub(1) {
            let (ax, ay) = positions[index - 1];
            let (bx, by) = positions[index];
            let (cx, cy) = positions[index + 1];
            if (bx - ax) * (cy - by) - (by - ay) * (cx - bx) != 0 {
                points.push(positions[index]);
            }
        }
        points.push(*positions.last().expect("route is not empty"));
        let source = &grid.ports[source_port];
        let target = &grid.ports[target_port];
        Route {
            edge,
            group: self.graph.edges[edge].group,
            source_port,
            target_port,
            source_port_key: (source.node, source.side, source.offset),
            target_port_key: (target.node, target.side, target.offset),
            source_side: source.side,
            target_side: target.side,
            bends: points.len() - 2,
            length: crossings.len() - 1,
            crossings,
            points,
        }
    }

    /// Occupies the grid with a route.
    pub fn commit(&mut self, route: Route) {
        self.occupy(&route);
        let edge = route.edge;
        self.routes[edge] = Some(route);
    }

    /// Release rebuilds occupancy: a shared segment may have several owners.
    pub fn release(&mut self, edge: usize) {
        if self.routes[edge].take().is_none() {
            return;
        }
        self.occupancy = Occupancy::new(self.grid.crossing_count());
        self.port_uses = vec![Vec::new(); self.grid.ports.len()];
        let routes: Vec<Route> = self.routes.iter().flatten().cloned().collect();
        for route in &routes {
            self.occupy(route);
        }
    }

    fn occupy(&mut self, route: &Route) {
        let grid = &self.grid;
        let group = route.group;
        let source = &grid.ports[route.source_port];
        let target = &grid.ports[route.target_port];
        let stub_crossings: HashSet<usize> =
            source.stub.iter().chain(&target.stub).copied().collect();
        let (source_label, target_label) = (source.id as u32 + 1, target.id as u32 + 1);
        let occupancy = &mut self.occupancy;
        fn bump(owner: &mut [u32], count: &mut [u16], index: usize, group: u32) {
            if owner[index] == 0 {
                owner[index] = group;
            }
            count[index] += 1;
        }
        // Port marks of a segment: the shared mark stays if all owners have one exit (entry) port.
        fn tag(
            exit_port: &mut [u32],
            entry_port: &mut [u32],
            count: u16,
            segment: usize,
            source_label: u32,
            target_label: u32,
        ) {
            if count == 1 {
                exit_port[segment] = source_label;
                entry_port[segment] = target_label;
                return;
            }
            if exit_port[segment] != source_label {
                exit_port[segment] = 0;
            }
            if entry_port[segment] != target_label {
                entry_port[segment] = 0;
            }
        }
        let crossings = &route.crossings;
        for index in 0..crossings.len() - 1 {
            let (a, b) = (crossings[index], crossings[index + 1]);
            if stub_crossings.contains(&a) && stub_crossings.contains(&b) {
                continue;
            }
            if a == source.crossing || b == target.crossing {
                continue;
            }
            let segment = a.min(b);
            if a.abs_diff(b) == 1 {
                bump(
                    &mut occupancy.horizontal_owner,
                    &mut occupancy.horizontal_count,
                    segment,
                    group,
                );
                let count = occupancy.horizontal_count[segment];
                tag(
                    &mut occupancy.horizontal_exit_port,
                    &mut occupancy.horizontal_entry_port,
                    count,
                    segment,
                    source_label,
                    target_label,
                );
            } else {
                bump(
                    &mut occupancy.vertical_owner,
                    &mut occupancy.vertical_count,
                    segment,
                    group,
                );
                let count = occupancy.vertical_count[segment];
                tag(
                    &mut occupancy.vertical_exit_port,
                    &mut occupancy.vertical_entry_port,
                    count,
                    segment,
                    source_label,
                    target_label,
                );
            }
        }
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if stub_crossings.contains(&crossing)
                && crossing != source.exit_crossing
                && crossing != target.exit_crossing
            {
                continue;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            if arrives_horizontally != leaves_horizontally {
                bump(
                    &mut occupancy.turning,
                    &mut occupancy.turning_count,
                    crossing,
                    group,
                );
            } else if arrives_horizontally {
                bump(
                    &mut occupancy.straight_horizontal,
                    &mut occupancy.straight_horizontal_count,
                    crossing,
                    group,
                );
            } else {
                bump(
                    &mut occupancy.straight_vertical,
                    &mut occupancy.straight_vertical_count,
                    crossing,
                    group,
                );
            }
        }
        for (port, outgoing) in [(source, true), (target, false)] {
            for &crossing in &port.stub {
                occupancy.stub_port[crossing] = port.id as u32 + 1;
                occupancy.stub_count[crossing] += 1;
            }
            self.port_uses[port.id].push(PortUse {
                edge: route.edge,
                group,
                outgoing,
            });
        }
    }

    /// A route of another grid is valid on this one: the same ports by node, side and offset, frame and node rules
    /// hold. Returns the route with this grid's port indexes.
    pub fn adopt(&self, route: &Route) -> Option<Route> {
        let grid = &self.grid;
        let source = grid.port_with_key(
            route.source_port_key.0,
            route.source_port_key.1,
            route.source_port_key.2,
        )?;
        let target = grid.port_with_key(
            route.target_port_key.0,
            route.target_port_key.1,
            route.target_port_key.2,
        )?;
        let edge = &self.graph.edges[route.edge];
        if source.node != edge.source || target.node != edge.target {
            return None;
        }
        let crossings = &route.crossings;
        if crossings[0] != source.crossing || *crossings.last()? != target.crossing {
            return None;
        }
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if crossing >= grid.crossing_count() {
                return None;
            }
            let flags = grid.flags[crossing];
            let in_stub = source.stub.contains(&crossing) || target.stub.contains(&crossing);
            if flags & BLOCKED != 0 && !in_stub {
                return None;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            if arrives_horizontally != leaves_horizontally && flags & FRAME_BANDS != 0 {
                return None;
            }
            if arrives_horizontally && leaves_horizontally && flags & HORIZONTAL_FRAME_BAND != 0 {
                return None;
            }
            if !arrives_horizontally && !leaves_horizontally && flags & VERTICAL_FRAME_BAND != 0 {
                return None;
            }
        }
        Some(Route {
            source_port: source.id,
            target_port: target.id,
            ..route.clone()
        })
    }

    /// Crossing on a shared path, as in the search: the relation came along the shared exit of the source port or the shared
    /// entry of the target port, or leaves onto the shared entry. Foreign occupancy at such a crossing is not checked.
    fn shared_crossing(
        &self,
        source_port: usize,
        target_port: usize,
        previous: usize,
        crossing: usize,
        next: usize,
    ) -> bool {
        let occupancy = &self.occupancy;
        let labels = |a: usize, b: usize| -> (u32, u32) {
            let segment = a.min(b);
            if a.abs_diff(b) == 1 {
                (
                    occupancy.horizontal_exit_port[segment],
                    occupancy.horizontal_entry_port[segment],
                )
            } else {
                (
                    occupancy.vertical_exit_port[segment],
                    occupancy.vertical_entry_port[segment],
                )
            }
        };
        let (source_label, target_label) = (source_port as u32 + 1, target_port as u32 + 1);
        let (arrival_exit, arrival_entry) = labels(previous, crossing);
        let (_, departure_entry) = labels(crossing, next);
        arrival_exit == source_label
            || arrival_entry == target_label
            || departure_entry == target_label
    }

    /// Step between neighbouring crossings a → b by the compatible rules: a foreign segment is allowed only as
    /// the shared exit of the source port or the shared entry of the target port.
    pub(crate) fn step_allowed(&self, route: &RouteContext, a: usize, b: usize) -> bool {
        let occupancy = &self.occupancy;
        let segment = a.min(b);
        let horizontal = a.abs_diff(b) == 1;
        let (owner, exit_port, entry_port) = if horizontal {
            (
                occupancy.horizontal_owner[segment],
                occupancy.horizontal_exit_port[segment],
                occupancy.horizontal_entry_port[segment],
            )
        } else {
            (
                occupancy.vertical_owner[segment],
                occupancy.vertical_exit_port[segment],
                occupancy.vertical_entry_port[segment],
            )
        };
        owner == 0
            || owner == route.group
            || exit_port == route.source_port as u32 + 1
            || entry_port == route.target_port as u32 + 1
    }

    /// Inner route crossing by the adopt and compatible rules: came from `previous`, leaving to `next`.
    /// None — forbidden; otherwise the cost of crossing a foreign straight line.
    pub(crate) fn crossing_cost(
        &self,
        route: &RouteContext,
        previous: usize,
        crossing: usize,
        next: usize,
    ) -> Option<f64> {
        let grid = &self.grid;
        let occupancy = &self.occupancy;
        let source = &grid.ports[route.source_port];
        let target = &grid.ports[route.target_port];
        let flags = grid.flags[crossing];
        let in_stub = source.stub.contains(&crossing) || target.stub.contains(&crossing);
        let arrives_horizontally = crossing.abs_diff(previous) == 1;
        let leaves_horizontally = next.abs_diff(crossing) == 1;
        let turning = arrives_horizontally != leaves_horizontally;
        if flags & BLOCKED != 0 && !in_stub {
            return None;
        }
        if turning && flags & FRAME_BANDS != 0 {
            return None;
        }
        if !turning && arrives_horizontally && flags & HORIZONTAL_FRAME_BAND != 0 {
            return None;
        }
        if !turning && !arrives_horizontally && flags & VERTICAL_FRAME_BAND != 0 {
            return None;
        }
        if in_stub {
            let stub_port = occupancy.stub_port[crossing];
            let foreign_stub = stub_port != 0
                && stub_port != source.id as u32 + 1
                && stub_port != target.id as u32 + 1;
            return if foreign_stub { None } else { Some(0.0) };
        }
        if occupancy.stub_port[crossing] != 0 {
            return None;
        }
        let junction = if self.makes_junction(route, previous, crossing, next) {
            self.parameters.costs.junction * route.importance
        } else {
            0.0
        };
        if self.shared_crossing(
            route.source_port,
            route.target_port,
            previous,
            crossing,
            next,
        ) {
            return Some(junction);
        }
        if turning {
            return if self.foreign_route_at(crossing, route.group) {
                None
            } else {
                Some(junction)
            };
        }
        let turning_group = occupancy.turning[crossing];
        if turning_group != 0 && turning_group != route.group {
            return None;
        }
        // Crossing a frame border costs as in the score, once on entering its band. Needed crossings are the same for
        // every path between the ends, so pricing all of them steers the router away from extra ones.
        let band = if arrives_horizontally {
            VERTICAL_FRAME_BAND
        } else {
            HORIZONTAL_FRAME_BAND
        };
        let frame = if flags & band != 0 && grid.flags[previous] & band == 0 {
            self.parameters.costs.frame_crossing * route.importance
        } else {
            0.0
        };
        let across = if arrives_horizontally {
            occupancy.straight_vertical[crossing]
        } else {
            occupancy.straight_horizontal[crossing]
        };
        Some(junction
            + frame
            + if across != 0 && across != route.group {
                self.parameters.costs.crossing * route.importance
            } else {
                0.0
            })
    }

    /// A route through `crossing` from `previous` to `next` makes a junction: lines meet there from all four sides, one
    /// of them turns, and they come from at least two nodes and go to at least two nodes — a fork and a merge in one
    /// point read as a crossroads. A fork of lines from one node or a merge into one node reads well and is no junction.
    pub(crate) fn makes_junction(&self, route: &RouteContext, previous: usize, crossing: usize, next: usize) -> bool {
        let width = self.grid.width;
        let occupancy = &self.occupancy;
        let side_of = |other: usize| -> usize {
            if other + 1 == crossing {
                2
            } else if other == crossing + 1 {
                0
            } else if other + width == crossing {
                3
            } else {
                1
            }
        };
        let mut sides = [false; 4];
        sides[side_of(previous)] = true;
        sides[side_of(next)] = true;
        if crossing % width > 0 && occupancy.horizontal_owner[crossing - 1] != 0 {
            sides[2] = true;
        }
        if crossing % width + 1 < width && occupancy.horizontal_owner[crossing] != 0 {
            sides[0] = true;
        }
        if crossing >= width && occupancy.vertical_owner[crossing - width] != 0 {
            sides[3] = true;
        }
        if crossing + width < occupancy.vertical_owner.len() && occupancy.vertical_owner[crossing] != 0 {
            sides[1] = true;
        }
        let turning = (previous.abs_diff(crossing) == 1) != (next.abs_diff(crossing) == 1);
        if !sides.iter().all(|&side| side) || !(turning || occupancy.turning[crossing] != 0) {
            return false;
        }
        let mut sources = HashSet::from([self.grid.ports[route.source_port].node]);
        let mut targets = HashSet::from([self.grid.ports[route.target_port].node]);
        for other in self.routes.iter().flatten() {
            if other.crossings.contains(&crossing) {
                sources.insert(self.graph.edges[other.edge].source);
                targets.insert(self.graph.edges[other.edge].target);
            }
        }
        if self.parameters.junction_of_one_node {
            // Lines of several groups: a fork or a merge of single relations reads as a crossroads too. The lines of
            // one fan share a group and may meet their spine from all sides.
            let mut groups = HashSet::from([route.group]);
            for other in self.routes.iter().flatten() {
                if other.crossings.contains(&crossing) {
                    groups.insert(other.group);
                }
            }
            return groups.len() >= 2;
        }
        sources.len() >= 2 && targets.len() >= 2
    }

    /// Group of segment a → b if it is occupied: for the reuse cost.
    pub(crate) fn step_owner(&self, a: usize, b: usize) -> u32 {
        let segment = a.min(b);
        if a.abs_diff(b) == 1 {
            self.occupancy.horizontal_owner[segment]
        } else {
            self.occupancy.vertical_owner[segment]
        }
    }

    /// A route can be laid over an occupied grid: no shared segments with foreign groups and no touching.
    pub fn compatible(&self, route: &Route) -> bool {
        let grid = &self.grid;
        let occupancy = &self.occupancy;
        let group = route.group;
        let source = &grid.ports[route.source_port];
        let target = &grid.ports[route.target_port];
        let crossings = &route.crossings;
        for index in 0..crossings.len() - 1 {
            let (a, b) = (crossings[index], crossings[index + 1]);
            let segment = a.min(b);
            let horizontal = a.abs_diff(b) == 1;
            let owner = if horizontal {
                occupancy.horizontal_owner[segment]
            } else {
                occupancy.vertical_owner[segment]
            };
            if owner != 0 && owner != group {
                // A shared exit or entry of its own port is allowed.
                let exit_port = if horizontal {
                    occupancy.horizontal_exit_port[segment]
                } else {
                    occupancy.vertical_exit_port[segment]
                };
                let entry_port = if horizontal {
                    occupancy.horizontal_entry_port[segment]
                } else {
                    occupancy.vertical_entry_port[segment]
                };
                if exit_port != route.source_port as u32 + 1
                    && entry_port != route.target_port as u32 + 1
                {
                    return false;
                }
            }
        }
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if source.stub.contains(&crossing) || target.stub.contains(&crossing) {
                let stub_port = occupancy.stub_port[crossing];
                if stub_port != 0
                    && stub_port != source.id as u32 + 1
                    && stub_port != target.id as u32 + 1
                {
                    return false;
                }
                continue;
            }
            if occupancy.stub_port[crossing] != 0 {
                return false;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            // On a shared path the crossing is shared, as in the search.
            if self.shared_crossing(
                route.source_port,
                route.target_port,
                crossings[index - 1],
                crossing,
                crossings[index + 1],
            ) {
                continue;
            }
            if arrives_horizontally != leaves_horizontally {
                if self.foreign_route_at(crossing, group) {
                    return false;
                }
            } else if occupancy.turning[crossing] != 0 && occupancy.turning[crossing] != group {
                return false;
            }
        }
        true
    }
}

/// Crossings of a straight line from point to point, excluding the start.
pub fn straight_line_crossings(from: (i32, i32), to: (i32, i32), grid_width: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    let (mut x, mut y) = from;
    while (x, y) != to {
        x += dx;
        y += dy;
        out.push(y as usize * grid_width + x as usize);
    }
    out
}
