//! Laying a hub path onto rails. The path is cut into straight pieces; the first lies on the source
//! port line, the last on the target port line or ends at a fan spine; a middle one picks a rail
//! of its band. A turn point is the crossing of neighbouring pieces' rails, so rails are chosen by
//! dynamic programming over pairs of neighbouring pieces: each segment is checked at once against the
//! router's occupancy rules. There is no grid search.

use crate::grid::{HORIZONTAL_FRAME_BAND, OPPOSITE_SIDE, STEP_X, STEP_Y, VERTICAL_FRAME_BAND};
use crate::hub_paths::HubPath;
use crate::hubs::HubGraph;
use crate::router::{Route, RouteContext, Router, TrunkGoal, straight_line_crossings};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// No more rails per piece are tried: the ones nearest to the band middle.
const MAX_CANDIDATES: usize = 12;
/// "Left edge" rail cost: a share of a rail per step from the side the piece turns to next.
const EDGE_PREFERENCE: f64 = 0.05;

/// Path end: target port or fan spine.
pub enum End<'g> {
    Port,
    Spine(&'g TrunkGoal<'g>),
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

/// Relation route, fan trunk (port and crossings) or an edge (hub, direction) with no room.
pub enum Realized {
    Route(Route),
    Trunk(usize, Vec<usize>),
    Closed(Option<(usize, usize)>),
}

/// Spine: vertical or not, its line and span along it.
struct Spine<'g> {
    vertical: bool,
    line: i32,
    span: (i32, i32),
    goal: &'g TrunkGoal<'g>,
}

pub fn realize(
    router: &Router,
    hubs: &HubGraph,
    path: &HubPath,
    edge: usize,
    end: End,
) -> Realized {
    let grid = &router.grid;
    let source = &grid.ports[path.source_port];
    let parameters = router.parameters();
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
        (None, Some(port)) => Some(&grid.ports[port]),
        (None, None) => return Realized::Closed(None),
        _ => None,
    };
    // A fan trunk is checked with its port at both ends: the shared exit and shared entry are its own.
    let context = RouteContext {
        group: router.graph().edges[edge].group,
        source_port: path.source_port,
        target_port: path.target_port.unwrap_or(path.source_port),
        importance: router.importance(edge),
    };

    // Directions in a row: port exit, hub steps, port entry; equal ones merge into pieces.
    let fixed_coordinate =
        |x: i32, y: i32, direction: usize| if direction & 1 == 0 { y } else { x };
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
        let along = (last.direction & 1 == 1) == spine.vertical;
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
        if runs[run].direction & 1 == 0 {
            (next_coordinate, coordinate)
        } else {
            (coordinate, next_coordinate)
        }
    };
    let width = grid.width;
    let at = |(x, y): (i32, i32)| y as usize * width + x as usize;
    let inside =
        |(x, y): (i32, i32)| x >= 0 && y >= 0 && x < grid.width as i32 && y < grid.height as i32;
    // End of the last piece: target port or meeting the spine.
    let final_point = |start: (i32, i32), coordinate: i32| -> Option<(i32, i32)> {
        if let Some(point) = target_point {
            return Some(point);
        }
        let spine = spine.as_ref().expect("spine");
        let direction = runs[count - 1].direction;
        let along = (direction & 1 == 1) == spine.vertical;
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
            let entry = if STEP_X[direction] + STEP_Y[direction] > 0 {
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
        if !along && grid.flags[at(meeting)] & (HORIZONTAL_FRAME_BAND | VERTICAL_FRAME_BAND) != 0 {
            return None;
        }
        Some(meeting)
    };
    // Costs along a piece rail: segments of one rail differ only in their ends, so the step and crossing
    // at every line point are checked by the router once. The sum runs in the same order as the pass.
    let line_costs: RefCell<HashMap<(usize, i32), LineCosts>> = RefCell::new(HashMap::new());
    let turn_costs: RefCell<HashMap<(usize, (i32, i32)), Option<f64>>> =
        RefCell::new(HashMap::new());
    // Segment of piece `run` from start to end: direction, length, steps and crossings by the router's rules.
    let segment_cost = |run: usize, start: (i32, i32), end: (i32, i32)| -> Option<f64> {
        let direction = runs[run].direction;
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let length = dx.abs() + dy.abs();
        if (dx.signum(), dy.signum()) != (STEP_X[direction], STEP_Y[direction]) {
            return None;
        }
        let at_port = run == 0 || (run == count - 1 && target_point.is_some());
        let shortest = if at_port {
            parameters.port_straight
        } else {
            parameters.min_run
        };
        if length < shortest || !inside(end) {
            return None;
        }
        // A line point is the coordinate along the piece direction; a rail is the cross coordinate.
        let horizontal = direction & 1 == 0;
        let (rail, from) = if horizontal {
            (start.1, start.0)
        } else {
            (start.0, start.1)
        };
        let delta = STEP_X[direction] + STEP_Y[direction];
        let cell = |along: i32| {
            if horizontal {
                at((along, rail))
            } else {
                at((rail, along))
            }
        };
        let mut memo = line_costs.borrow_mut();
        let line = memo.entry((run, rail)).or_insert_with(|| {
            let size = if horizontal { grid.width } else { grid.height };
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
            // a line of another relation of the same port: it costs a rail like any step.
            let step = *line.steps[along as usize].get_or_insert_with(|| {
                let (a, b) = (cell(along), cell(next));
                router.step_allowed(&context, a, b).then(|| {
                    (if router.step_owner(a, b) == 0 { parameters.costs.length } else { 1.0 }) * context.importance
                })
            });
            cost += step?;
            // Inner crossings of the segment; the end is a turn or the path end, checked by the caller.
            if cell(next) != at(end) {
                let crossing = *line.crossings[next as usize].get_or_insert_with(|| {
                    router.crossing_cost(&context, cell(along), cell(next), cell(next + delta))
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
        // The turn after piece `run` is bend number run + 1: its cost grows as in the score.
        let number = run + 1;
        let mut bend = parameters.costs.bend * (1.0 + run as f64 * parameters.bend_progression);
        if number > parameters.soft_bends {
            bend += parameters.costs.too_many_bends;
        }
        Some(cost + bend * context.importance)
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
    let preference = |run: usize, coordinate: i32| -> f64 {
        if run == 0 || run == count - 1 {
            return 0.0;
        }
        let (from, to) = runs[run].lane;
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

    let points = if count == 1 {
        let Some(end) = final_point(source_point, runs[0].candidates[0]) else {
            return Realized::Closed(closing(0));
        };
        if segment_cost(0, source_point, end).is_none() {
            return Realized::Closed(closing(0));
        }
        vec![source_point, end]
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
        let Some((_, (mut previous, mut current), end)) = best else {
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
        points
    };
    let crossings = crossings_of(&points, width);
    let Some(target_port) = path.target_port.filter(|_| spine.is_none()) else {
        return Realized::Trunk(path.source_port, crossings);
    };
    let route = router.make_route(edge, path.source_port, target_port, crossings);
    match router
        .adopt(&route)
        .filter(|route| router.compatible(route) && router.runs_long_enough(route))
    {
        Some(route) => Realized::Route(route),
        None => Realized::Closed(first_step_of(path)),
    }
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

fn crossings_of(points: &[(i32, i32)], width: usize) -> Vec<usize> {
    let mut crossings = vec![points[0].1 as usize * width + points[0].0 as usize];
    for pair in points.windows(2) {
        crossings.extend(straight_line_crossings(pair[0], pair[1], width));
    }
    crossings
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
