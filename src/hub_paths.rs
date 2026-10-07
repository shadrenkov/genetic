//! Path over the hub graph: Dijkstra over "hub × direction" states. Starts are the hubs on the source node's
//! sides, targets are the hubs on the target node's sides. Cost is the length between hub centres plus bends
//! weighted by relation importance; port sides cost as in the router. A full edge is closed to other groups (no load cost).

use crate::genes::AvoidedSides;
use crate::grid::OPPOSITE_SIDE;
use crate::hubs::HubGraph;
use crate::router::Router;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

/// Hub path: end ports and consecutive hubs with the direction of the step that entered each.
/// The first element is the source-side hub with the port exit direction. A fan trunk has no target port.
#[derive(Debug, Clone, PartialEq)]
pub struct HubPath {
    pub source_port: usize,
    pub target_port: Option<usize>,
    /// Node, side and offset of the ports: they let the path move onto a child's grid.
    pub source_key: (usize, usize, i32),
    pub target_key: Option<(usize, usize, i32)>,
    pub steps: Vec<(usize, usize)>,
}

impl HubPath {
    /// The path on a lattice moved by `shift` bands — columns and rows removed before the cells — from one that was
    /// `from_width` vertical bands wide to one `to_width` × `to_height` bands. None if a step falls off the lattice.
    pub fn translated(&self, from_width: usize, to_width: usize, to_height: usize, shift: (i32, i32)) -> Option<HubPath> {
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
    pub fn rebind(&self, router: &Router, graph: &HubGraph) -> Option<HubPath> {
        let grid = &router.grid;
        let (node, side, offset) = self.source_key;
        let source = grid.port_with_key(node, side, offset)?;
        let target = match self.target_key {
            Some((node, side, offset)) => Some(grid.port_with_key(node, side, offset)?),
            None => None,
        };
        let (first_hub, first_direction) = *self.steps.first()?;
        if first_direction != source.side
            || first_hub != graph.side_hub(source.node, source.side)
            || !router.port_is_open(source.id)
        {
            return None;
        }
        if let Some(target) = target
            && (self.steps.last()?.0 != graph.side_hub(target.node, target.side)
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

/// Where the path goes: start node with the relation direction, and the target — a node or the hubs at a fan spine.
pub struct HubRequest<'r> {
    pub edge: usize,
    pub start_node: usize,
    pub outgoing: bool,
    pub target: HubTarget,
    pub avoided: Option<&'r AvoidedSides>,
    /// A relation of a strict fan: a port whose straight piece holds only lines of the relation's own group is
    /// open to it — the trunk of the fan may turn where the port of the next item begins.
    pub own_trunk: bool,
}

pub enum HubTarget {
    Node(usize),
    Hubs(Vec<usize>),
}

/// Edge occupancy by groups: hub index × 4 + direction → groups.
#[derive(Debug, Clone)]
pub struct HubUsage {
    groups: Vec<Vec<u32>>,
}

impl HubUsage {
    pub fn new(graph: &HubGraph) -> HubUsage {
        HubUsage {
            groups: vec![Vec::new(); graph.hub_count() * 4],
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
        let index = hub * 4 + direction;
        let users = &self.groups[index];
        if users.contains(&group) {
            return true;
        }
        users.len() < graph.capacity[index] as usize
    }

    /// A path occupies its edges in both directions.
    pub fn occupy(&mut self, graph: &HubGraph, path: &HubPath, group: u32) {
        for pair in path.steps.windows(2) {
            let (from, (to, direction)) = (pair[0].0, pair[1]);
            for (hub, step) in [(from, direction), (to, OPPOSITE_SIDE[direction])] {
                let users = &mut self.groups[hub * 4 + step];
                if !users.contains(&group) {
                    users.push(group);
                }
            }
        }
        let _ = graph;
    }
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

/// Best hub path. `closed` — edges where rail placement already found no room.
pub fn find_hub_path(
    router: &Router,
    graph: &HubGraph,
    usage: &HubUsage,
    request: &HubRequest,
    closed: &HashSet<(usize, usize)>,
) -> Option<HubPath> {
    let grid = &router.grid;
    let edge = request.edge;
    let avoided = request.avoided;
    let group = router.graph().edges[edge].group;
    let importance = router.importance(edge);
    let parameters = router.parameters();
    let step_cost = parameters.costs.length * importance;
    // Bend number `made + 1` costs as in the score: it grows with each bend, beyond soft_bends it costs more.
    let bend_cost = |made: usize| {
        let mut cost = parameters.costs.bend * (1.0 + made as f64 * parameters.bend_progression);
        if made + 1 > parameters.soft_bends {
            cost += parameters.costs.too_many_bends;
        }
        cost * importance
    };
    let distance = |a: (i32, i32), b: (i32, i32)| ((a.0 - b.0).abs() + (a.1 - b.1).abs()) as f64;

    let open_ports = |node: usize, outgoing: bool| -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        for side_ports in &grid.ports_by_node[node] {
            for &port in side_ports {
                let side = grid.ports[port].side;
                let side_avoided = avoided.is_some_and(|avoided| {
                    if outgoing {
                        avoided.outgoing.contains(&side)
                    } else {
                        avoided.incoming.contains(&side)
                    }
                });
                let open = router.port_is_open(port) || (request.own_trunk && router.port_is_open_to(port, group));
                if side_avoided || !open {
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
    let goals = match &request.target {
        HubTarget::Node(node) => open_ports(*node, false),
        HubTarget::Hubs(_) => Vec::new(),
    };
    if starts.is_empty() || (goals.is_empty() && matches!(request.target, HubTarget::Node(_))) {
        return None;
    }
    // Heuristic: distance to the nearest target hub; it never exceeds the remaining path cost.
    let goal_hubs: Vec<(i32, i32)> = match &request.target {
        HubTarget::Node(node) => (0..4)
            .map(|side| graph.center(graph.side_hub(*node, side)))
            .collect(),
        HubTarget::Hubs(hubs) => hubs.iter().map(|&hub| graph.center(hub)).collect(),
    };
    let heuristic = |hub: usize| -> f64 {
        let center = graph.center(hub);
        goal_hubs
            .iter()
            .map(|&goal| distance(center, goal))
            .fold(f64::INFINITY, f64::min)
            * step_cost
    };
    // State: hub, arrival direction and bends made so far (capped), so bends grow in price as in the score.
    const BENDS: usize = 8;
    let encode = |hub: usize, direction: usize, bends: usize| (hub * 4 + direction) * (BENDS + 1) + bends.min(BENDS);
    let decode = |state: usize| (state / (4 * (BENDS + 1)), (state / (BENDS + 1)) % 4, state % (BENDS + 1));
    let state_count = graph.hub_count() * 4 * (BENDS + 1);
    let mut best = vec![f64::INFINITY; state_count];
    let mut parent: Vec<i64> = vec![-1; state_count];
    let mut start_port = vec![usize::MAX; state_count];
    let mut heap = BinaryHeap::new();
    for &(port, cost) in &starts {
        let side = grid.ports[port].side;
        let hub = graph.side_hub(request.start_node, side);
        let state = encode(hub, side, 0);
        let port_point = (grid.ports[port].x, grid.ports[port].y);
        let total = cost + distance(port_point, graph.center(hub)) * step_cost;
        if total < best[state] {
            best[state] = total;
            start_port[state] = port;
            heap.push(Entry {
                cost: total + heuristic(hub),
                state,
            });
        }
    }
    let mut found: Option<(f64, usize, Option<usize>)> = None;
    while let Some(Entry { cost: key, state }) = heap.pop() {
        let cost = best[state];
        let (hub, direction, bends) = decode(state);
        if key > cost + heuristic(hub) + 1e-9 {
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
        }
        // Target: a hub on the target's side; the last step enters the node straight or with a bend, never backwards.
        for &(port, port_cost) in &goals {
            let side = grid.ports[port].side;
            let HubTarget::Node(target) = request.target else {
                break;
            };
            if graph.side_hub(target, side) != hub {
                continue;
            }
            let inward = OPPOSITE_SIDE[side];
            let extra = if direction == inward {
                0.0
            } else if direction != side {
                bend_cost(bends)
            } else {
                continue;
            };
            let port_point = (grid.ports[port].x, grid.ports[port].y);
            let total =
                cost + extra + port_cost + distance(graph.center(hub), port_point) * step_cost;
            if found.is_none_or(|(best_total, _, _)| total < best_total) {
                found = Some((total, state, Some(port)));
            }
        }
        for turn in 0..3 {
            let next_direction = match turn {
                0 => direction,
                1 => (direction + 1) % 4,
                _ => (direction + 3) % 4,
            };
            let Some(next) = graph.neighbour(hub, next_direction) else {
                continue;
            };
            if closed.contains(&(hub, next_direction))
                || !usage.open_for(
                    graph,
                    hub,
                    next_direction,
                    group,
                )
            {
                continue;
            }
            let turned = next_direction != direction;
            let next_state = encode(next, next_direction, bends + turned as usize);
            let total = cost
                + distance(graph.center(hub), graph.center(next)) * step_cost
                + if turned { bend_cost(bends) } else { 0.0 };
            if total < best[next_state] {
                best[next_state] = total;
                parent[next_state] = state as i64;
                start_port[next_state] = start_port[state];
                heap.push(Entry {
                    cost: total + heuristic(next),
                    state: next_state,
                });
            }
        }
    }
    let (_, goal_state, target_port) = found?;
    let mut steps = Vec::new();
    let mut state = goal_state as i64;
    while state >= 0 {
        let (hub, direction, _) = decode(state as usize);
        steps.push((hub, direction));
        state = parent[state as usize];
    }
    steps.reverse();
    let key = |port: usize| {
        let port = &grid.ports[port];
        (port.node, port.side, port.offset)
    };
    Some(HubPath {
        source_port: start_port[goal_state],
        target_port,
        source_key: key(start_port[goal_state]),
        target_key: target_port.map(key),
        steps,
    })
}
