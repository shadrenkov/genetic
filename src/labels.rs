//! Relation labels after routing: candidates on route pieces, filtering, assignment.
//!
//! A label is a rectangle in rails. A candidate sits above or below a horizontal piece, left or
//! right of a vertical one, at the source, in the middle or at the target. A fan relation label sits on its own
//! branch; a fan's shared label on the trunk. Each wrap of a label into one, two or three lines
//! gives its own candidates; an extra line costs `extra_line`. Assignment: labels with the fewest places first,
//! then repair by swapping with one neighbouring label.

use crate::graph::{DiagramGraph, FanDirection};
use crate::router::Router;
use crate::settings::LabelSettings;
use crate::sizes::RailSizes;
use crate::text::EdgeLabelShape;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl LabelBox {
    fn overlaps(&self, other: &LabelBox, gap: f64) -> bool {
        self.x0 < other.x1 + gap
            && other.x0 < self.x1 + gap
            && self.y0 < other.y1 + gap
            && other.y0 < self.y1 + gap
    }

    fn touches_segment(&self, segment: &Segment, clearance: f64) -> bool {
        segment.x1 >= self.x0 - clearance
            && segment.x0 <= self.x1 + clearance
            && segment.y1 >= self.y0 - clearance
            && segment.y0 <= self.y1 + clearance
    }

    fn distance_to_segment(&self, segment: &Segment) -> f64 {
        let dx = (segment.x0 - self.x1).max(self.x0 - segment.x1).max(0.0);
        let dy = (segment.y0 - self.y1).max(self.y0 - segment.y1).max(0.0);
        dx.hypot(dy)
    }
}

/// Segment in rails, x0 ≤ x1, y0 ≤ y1.
#[derive(Debug, Clone, Copy)]
struct Segment {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    edge: usize,
    group: u32,
}

impl Segment {
    /// The two segments lie on one line and overlap by more than a point.
    fn shares_line(&self, other: &Segment) -> bool {
        let horizontal = self.y0 == self.y1 && other.y0 == other.y1 && self.y0 == other.y0;
        let vertical = self.x0 == self.x1 && other.x0 == other.x1 && self.x0 == other.x0;
        (horizontal && self.x0.max(other.x0) < self.x1.min(other.x1))
            || (vertical && self.y0.max(other.y0) < self.y1.min(other.y1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPlace {
    Center,
    Source,
    Target,
}

/// Placed label: text lines and technology of the chosen wrap, the relation whose piece it sits on,
/// rectangle, piece orientation.
#[derive(Debug, Clone)]
pub struct PlacedLabel {
    pub lines: Vec<String>,
    pub technology: Option<String>,
    pub edge: usize,
    pub label_box: LabelBox,
    /// The piece under the label is horizontal: the label is above or below it; otherwise beside it.
    pub along_horizontal: bool,
    pub penalty: f64,
    /// Shared label of a fan.
    pub fan: Option<usize>,
    /// For the shared label of a fan with a root: how many relations of the fan run under the label's centre, and how
    /// many of the fan are routed. The label is on the root when the two are equal. None for a fan without a root —
    /// its relations leave the shared node on several sides — and for a split fan: there is no root to sit on.
    pub fan_cover: Option<(usize, usize)>,
}

impl PlacedLabel {
    /// A fan's shared label off the root of its tree, when the tree has a root: on the spine past the first branch or
    /// on a leaf.
    pub fn off_fan_root(&self) -> bool {
        self.fan_cover.is_some_and(|(under, routed)| under < routed)
    }
}

/// Label that found no place: the relations it belongs to.
#[derive(Debug, Clone)]
pub struct MissingLabel {
    pub text: String,
    pub edges: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct LabelPlacement {
    pub placed: Vec<PlacedLabel>,
    pub missing: Vec<MissingLabel>,
    pub penalty: f64,
    /// The lowest penalty one placed label can have; below zero for the bonus of a long run.
    pub best: f64,
}

/// What to label: a relation label or a fan's shared label.
struct LabelItem {
    text: String,
    shapes: Vec<EdgeLabelShape>,
    edges: Vec<usize>,
    on_fan_trunk: bool,
    /// The fan has a root — a piece all its routed relations share at the shared node — and is not split.
    has_root: bool,
    fan: Option<usize>,
    /// Routed relations of the item.
    routed: usize,
    candidates: Vec<LabelCandidate>,
}

#[derive(Debug, Clone)]
struct LabelCandidate {
    label_box: LabelBox,
    along_horizontal: bool,
    penalty: f64,
    edge: usize,
    shape: usize,
    /// For a fan's shared label: relations of the fan under the label's centre.
    fan_cover: usize,
}

/// Straight route piece: no change of direction and no change of sharing with other routes.
#[derive(Debug, Clone)]
struct RouteRun {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    horizontal: bool,
    shared: bool,
}

fn route_runs(router: &Router, route: &crate::router::Route) -> Vec<RouteRun> {
    let grid = &router.grid;
    let source = &grid.ports[route.source_port];
    let target = &grid.ports[route.target_port];
    let crossings = &route.crossings;
    let mut runs: Vec<RouteRun> = Vec::new();
    let mut last_step: Option<(isize, bool)> = None;
    for index in 0..crossings.len() - 1 {
        let (a, b) = (crossings[index], crossings[index + 1]);
        let horizontal = a.abs_diff(b) == 1;
        let segment = a.min(b);
        let in_stub = a == source.crossing
            || b == target.crossing
            || (source.stub.contains(&a) && source.stub.contains(&b))
            || (target.stub.contains(&a) && target.stub.contains(&b));
        let count = if in_stub {
            1
        } else {
            router.segment_route_count(segment, horizontal)
        };
        let shared = count > 1;
        let step = b as isize - a as isize;
        let (bx, by) = grid.crossing_position(b);
        if last_step == Some((step, shared)) {
            let run = runs.last_mut().expect("piece exists");
            run.x1 = bx as f64;
            run.y1 = by as f64;
        } else {
            let (ax, ay) = grid.crossing_position(a);
            runs.push(RouteRun {
                x0: ax as f64,
                y0: ay as f64,
                x1: bx as f64,
                y1: by as f64,
                horizontal,
                shared,
            });
            last_step = Some((step, shared));
        }
    }
    runs
}

/// Segment lies on the piece the label is attached to.
fn segment_on_run(segment: &Segment, run: &RouteRun) -> bool {
    let (rx0, rx1) = (run.x0.min(run.x1), run.x0.max(run.x1));
    let (ry0, ry1) = (run.y0.min(run.y1), run.y0.max(run.y1));
    segment.x0 <= rx1
        && segment.x1 >= rx0
        && segment.y0 <= ry1
        && segment.y1 >= ry0
        && if run.horizontal {
            segment.y0 == segment.y1 && segment.y0 == ry0
        } else {
            segment.x0 == segment.x1 && segment.x0 == rx0
        }
}

/// Candidates of one piece: three places along and two sides.
fn run_candidates(
    run: &RouteRun,
    width: f64,
    height: f64,
    clearance: f64,
    settings: &LabelSettings,
    edge: usize,
    shape: usize,
) -> Vec<LabelCandidate> {
    let costs = &settings.costs;
    let place_penalty = |place: LabelPlace| match place {
        LabelPlace::Center => costs.center,
        LabelPlace::Source => costs.source,
        LabelPlace::Target => costs.target,
    };
    let mut out = Vec::new();
    if run.horizontal {
        let (xa, xb) = (run.x0.min(run.x1), run.x0.max(run.x1));
        let length = xb - xa;
        if length < settings.min_run_for_label {
            return out;
        }
        let toward_target = if run.x1 > run.x0 { 1.0 } else { -1.0 };
        let places = [
            (LabelPlace::Center, (xa + xb) / 2.0),
            (
                LabelPlace::Source,
                run.x0 + toward_target * (width / 2.0 + settings.end_inset),
            ),
            (
                LabelPlace::Target,
                run.x1 - toward_target * (width / 2.0 + settings.end_inset),
            ),
        ];
        for (place, center_x) in places {
            if center_x < xa - 1e-9 || center_x > xb + 1e-9 {
                continue;
            }
            let overhang =
                (xa - (center_x - width / 2.0)).max(0.0) + (center_x + width / 2.0 - xb).max(0.0);
            for below in [false, true] {
                let y = run.y0;
                let label_box = if below {
                    LabelBox {
                        x0: center_x - width / 2.0,
                        x1: center_x + width / 2.0,
                        y0: y + clearance,
                        y1: y + clearance + height,
                    }
                } else {
                    LabelBox {
                        x0: center_x - width / 2.0,
                        x1: center_x + width / 2.0,
                        y0: y - clearance - height,
                        y1: y - clearance,
                    }
                };
                let penalty = costs.horizontal
                    + place_penalty(place)
                    + if below { costs.below } else { 0.0 }
                    + overhang * costs.overhang_per_rail
                    - length.min(settings.long_run) * costs.length_bonus;
                out.push(LabelCandidate {
                    label_box,
                    along_horizontal: true,
                    penalty,
                    edge,
                    shape,
                    fan_cover: 0,
                });
            }
        }
    } else {
        let (ya, yb) = (run.y0.min(run.y1), run.y0.max(run.y1));
        let length = yb - ya;
        if length
            < settings
                .min_run_for_label
                .max(height + 2.0 * settings.end_inset)
        {
            return out;
        }
        let toward_target = if run.y1 > run.y0 { 1.0 } else { -1.0 };
        let places = [
            (LabelPlace::Center, (ya + yb) / 2.0),
            (
                LabelPlace::Source,
                run.y0 + toward_target * (height / 2.0 + settings.end_inset),
            ),
            (
                LabelPlace::Target,
                run.y1 - toward_target * (height / 2.0 + settings.end_inset),
            ),
        ];
        for (place, center_y) in places {
            for right in [false, true] {
                let x = run.x0;
                let label_box = if right {
                    LabelBox {
                        x0: x + clearance,
                        x1: x + clearance + width,
                        y0: center_y - height / 2.0,
                        y1: center_y + height / 2.0,
                    }
                } else {
                    LabelBox {
                        x0: x - clearance - width,
                        x1: x - clearance,
                        y0: center_y - height / 2.0,
                        y1: center_y + height / 2.0,
                    }
                };
                let penalty = costs.vertical + place_penalty(place)
                    - length.min(settings.long_run) * costs.length_bonus;
                out.push(LabelCandidate {
                    label_box,
                    along_horizontal: false,
                    penalty,
                    edge,
                    shape,
                    fan_cover: 0,
                });
            }
        }
    }
    out
}

/// Places labels of all relations and fans. `off_root_bias` is the price of a fan's shared label off the root in
/// label penalty units: such candidates are tried after those on the root; 0 — the order is by penalty alone.
pub fn place_labels(
    graph: &DiagramGraph,
    router: &Router,
    sizes: &RailSizes,
    settings: &LabelSettings,
    off_root_bias: f64,
    split_fans: &[usize],
) -> LabelPlacement {
    let grid = &router.grid;
    let clearance = sizes.label_clearance;
    let mut segments = Vec::new();
    for route in router.routes.iter().flatten() {
        for pair in route.points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            segments.push(Segment {
                x0: x0.min(x1) as f64,
                y0: y0.min(y1) as f64,
                x1: x0.max(x1) as f64,
                y1: y0.max(y1) as f64,
                edge: route.edge,
                group: route.group,
            });
        }
    }
    // Shared ports carry no label.
    let shared_ports: HashSet<usize> = router
        .port_uses
        .iter()
        .enumerate()
        .filter(|(_, uses)| {
            uses.iter()
                .map(|port_use| port_use.group)
                .collect::<HashSet<_>>()
                .len()
                > 1
        })
        .map(|(port, _)| port)
        .collect();
    let port_zone = sizes.port_straight as f64 + settings.shared_port_zone;
    let mut frame_lines = Vec::new();
    for frame in &grid.frame_rects {
        for (x0, y0, x1, y1) in [
            (frame.x0, frame.y0, frame.x1, frame.y0),
            (frame.x0, frame.y1, frame.x1, frame.y1),
            (frame.x0, frame.y0, frame.x0, frame.y1),
            (frame.x1, frame.y0, frame.x1, frame.y1),
        ] {
            frame_lines.push(Segment {
                x0,
                y0,
                x1,
                y1,
                edge: usize::MAX,
                group: 0,
            });
        }
    }
    let titles: Vec<LabelBox> = grid
        .frame_rects
        .iter()
        .map(|frame| LabelBox {
            x0: frame.title.x0,
            y0: frame.title.y0,
            x1: frame.title.x0 + frame.title.width,
            y1: frame.title.y0 + frame.title.height,
        })
        .collect();

    let mut items: Vec<LabelItem> = Vec::new();
    for (index, edge) in graph.edges.iter().enumerate() {
        let shapes = sizes.edge_label_shapes(edge.label.as_deref(), edge.technology.as_deref());
        if !shapes.is_empty() {
            items.push(LabelItem {
                text: [edge.label.as_deref(), edge.technology.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" "),
                shapes,
                edges: vec![index],
                on_fan_trunk: false,
                has_root: false,
                fan: None,
                routed: 0,
                candidates: Vec::new(),
            });
        }
    }
    for (index, fan) in graph.fans.iter().enumerate() {
        let shapes = sizes.edge_label_shapes(fan.label.as_deref(), fan.technology.as_deref());
        if shapes.is_empty() {
            continue;
        }
        // A shared label nobody carries is not drawn: every relation of the fan has its own. With the price of a
        // label off the root it takes no place either; without the price it is placed as before.
        if off_root_bias != 0.0 && !crate::fans::has_shared_label(graph, index) {
            continue;
        }
        let text = [fan.label.as_deref(), fan.technology.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        // The shared label goes once on the trunk. A fan without a trunk — its routes share no segment — repeats it on
        // every branch: one label on one branch would read as that branch's own.
        if fan_has_trunk(router, &fan.edges) {
            items.push(LabelItem {
                text,
                shapes,
                edges: fan.edges.clone(),
                on_fan_trunk: true,
                has_root: !split_fans.contains(&index)
                    && !root_runs(router, &fan.edges, fan.direction == FanDirection::Outgoing).is_empty(),
                fan: Some(index),
                routed: 0,
                candidates: Vec::new(),
            });
        } else {
            for &edge in &fan.edges {
                items.push(LabelItem {
                    text: text.clone(),
                    shapes: shapes.clone(),
                    edges: vec![edge],
                    on_fan_trunk: false,
                    has_root: false,
                    fan: None,
                    routed: 0,
                candidates: Vec::new(),
                });
            }
        }
    }
    for item in &mut items {
        let own_edges: HashSet<usize> = item.edges.iter().copied().collect();
        let item_group = router.routes[item.edges[0]]
            .as_ref()
            .map(|route| route.group);
        let fan_direction = item.fan.map(|fan| graph.fans[fan].direction);
        let mut root_added = false;
        for &edge in &item.edges {
            let Some(route) = &router.routes[edge] else {
                continue;
            };
            let ports_near: Vec<(f64, f64)> = [route.source_port, route.target_port]
                .iter()
                .filter(|port| shared_ports.contains(port))
                .map(|&port| (grid.ports[port].x as f64, grid.ports[port].y as f64))
                .collect();
            let mut runs = route_runs(router, route);
            let own_runs = runs.len();
            // The root first: its straight pieces whole, from the shared node's port to the first branch. The route's
            // own pieces cut the root at the end of the port's straight piece, and neither part may hold the label.
            if item.on_fan_trunk && off_root_bias != 0.0 && !root_added {
                root_added = true;
                runs.extend(root_runs(router, &item.edges, fan_direction == Some(FanDirection::Outgoing)));
            }
            for (run_index, run) in runs.iter().enumerate() {
                // A fan's shared label goes on the trunk or spine, not on a branch into a target port.
                // A fan relation's own label goes on its own piece.
                if run_index >= own_runs {
                    // A piece of the root.
                } else if item.on_fan_trunk {
                    let branch = if fan_direction == Some(FanDirection::Outgoing) { own_runs - 1 } else { 0 };
                    if run_index == branch && own_runs > 1 {
                        continue;
                    }
                } else if run.shared {
                    continue;
                }
                let shaped = item.shapes.iter().enumerate().flat_map(|(shape, form)| {
                    let extra = (form.lines.len().max(1) - 1) as f64 * settings.costs.extra_line;
                    run_candidates(
                        run,
                        form.width,
                        form.height,
                        clearance,
                        settings,
                        edge,
                        shape,
                    )
                    .into_iter()
                    .map(move |mut candidate| {
                        candidate.penalty += extra;
                        candidate
                    })
                });
                for mut candidate in shaped {
                    let label_box = candidate.label_box;
                    if label_box.x0 < 0.0
                        || label_box.y0 < 0.0
                        || label_box.x1 > (grid.width - 1) as f64
                        || label_box.y1 > (grid.height - 1) as f64
                    {
                        continue;
                    }
                    let node_boxes = grid.node_boxes.iter().map(|node| LabelBox {
                        x0: node.x0,
                        y0: node.y0,
                        x1: node.x1,
                        y1: node.y1,
                    });
                    if node_boxes
                        .clone()
                        .any(|node| label_box.overlaps(&node, clearance))
                    {
                        continue;
                    }
                    if titles
                        .iter()
                        .any(|title| label_box.overlaps(title, clearance))
                    {
                        continue;
                    }
                    if frame_lines
                        .iter()
                        .any(|line| label_box.touches_segment(line, clearance * 0.5))
                    {
                        continue;
                    }
                    let near_shared_port = ports_near.iter().any(|&(x, y)| {
                        label_box.distance_to_segment(&Segment {
                            x0: x,
                            y0: y,
                            x1: x,
                            y1: y,
                            edge: 0,
                            group: 0,
                        }) < port_zone
                    });
                    if near_shared_port {
                        continue;
                    }
                    // Foreign lines and the label's other pieces do not pass through the label.
                    let mut blocked = false;
                    let mut ambiguous = 0;
                    let mut near: Vec<&Segment> = Vec::new();
                    let is_mine = |segment: &Segment| {
                        own_edges.contains(&segment.edge)
                            || (item.on_fan_trunk && Some(segment.group) == item_group)
                    };
                    for segment in &segments {
                        let mine = is_mine(segment);
                        if mine && segment_on_run(segment, run) {
                            continue;
                        }
                        if label_box.touches_segment(segment, clearance * 0.99) {
                            blocked = true;
                            break;
                        }
                        if !mine
                            && label_box.distance_to_segment(segment) < settings.ambiguity_distance
                        {
                            if settings.ambiguity_per_line {
                                near.push(segment);
                            } else {
                                ambiguous += 1;
                            }
                        }
                    }
                    if blocked {
                        continue;
                    }
                    // Relations of one port share a segment: it is one line. A segment on the line of the label's
                    // own relation is that relation's line too.
                    for (index, segment) in near.iter().enumerate() {
                        let own_line = segments
                            .iter()
                            .any(|other| is_mine(other) && segment.shares_line(other));
                        let counted = near[..index].iter().any(|other| segment.shares_line(other));
                        if !own_line && !counted {
                            ambiguous += 1;
                        }
                    }
                    candidate.penalty += ambiguous as f64 * settings.costs.ambiguity;
                    if item.on_fan_trunk {
                        // Relations of the fan whose line runs along the piece under the label's centre.
                        let centre_x = (label_box.x0 + label_box.x1) / 2.0;
                        let centre_y = (label_box.y0 + label_box.y1) / 2.0;
                        let mut under: Vec<usize> = segments
                            .iter()
                            .filter(|segment| {
                                own_edges.contains(&segment.edge)
                                    && segment_on_run(segment, run)
                                    && if run.horizontal {
                                        segment.x0 <= centre_x && centre_x <= segment.x1
                                    } else {
                                        segment.y0 <= centre_y && centre_y <= segment.y1
                                    }
                            })
                            .map(|segment| segment.edge)
                            .collect();
                        under.sort_unstable();
                        under.dedup();
                        candidate.fan_cover = under.len();
                    }
                    item.candidates.push(candidate);
                }
            }
        }
        // A fan's shared label tries the root first: a candidate off the root is as much worse as the score says.
        let routed = item.edges.iter().filter(|&&edge| router.routes[edge].is_some()).count();
        item.routed = routed;
        let on_trunk = item.on_fan_trunk && item.has_root;
        let order = move |candidate: &LabelCandidate| {
            if on_trunk && candidate.fan_cover < routed && off_root_bias != 0.0 {
                candidate.penalty + off_root_bias
            } else {
                candidate.penalty
            }
        };
        item.candidates
            .sort_by(|first, second| order(first).total_cmp(&order(second)));
        item.candidates.truncate(settings.max_candidates);
    }
    let mut placement = assign_labels(items, settings.label_gap);
    // The best penalty any placed label can get: the cheaper orientation and place, the longest run's bonus.
    let costs = &settings.costs;
    let best = costs.horizontal.min(costs.vertical) + costs.center.min(costs.source).min(costs.target)
        - settings.long_run * costs.length_bonus;
    placement.best = best;
    placement
}

/// Assignment: labels with the fewest candidates first, then repair by swapping.
fn assign_labels(items: Vec<LabelItem>, gap: f64) -> LabelPlacement {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&index| items[index].candidates.len());
    let mut chosen: HashMap<usize, usize> = HashMap::new();
    let conflicts = |chosen: &HashMap<usize, usize>,
                     candidate: &LabelCandidate,
                     except: Option<usize>|
     -> Vec<usize> {
        let mut hits: Vec<usize> = chosen
            .iter()
            .filter(|&(&item, &choice)| {
                Some(item) != except
                    && candidate
                        .label_box
                        .overlaps(&items[item].candidates[choice].label_box, gap)
            })
            .map(|(&item, _)| item)
            .collect();
        hits.sort_unstable();
        hits
    };
    for &item in &order {
        if let Some(free) = (0..items[item].candidates.len())
            .find(|&choice| conflicts(&chosen, &items[item].candidates[choice], None).is_empty())
        {
            chosen.insert(item, free);
        }
    }
    // Repair: a label without a place tries a candidate that blocks one neighbour and moves that neighbour.
    for &item in &order {
        if chosen.contains_key(&item) || items[item].candidates.is_empty() {
            continue;
        }
        for choice in 0..items[item].candidates.len() {
            let hits = conflicts(&chosen, &items[item].candidates[choice], None);
            if hits.len() != 1 {
                continue;
            }
            let other = hits[0];
            let previous = chosen.remove(&other).expect("neighbouring label is placed");
            chosen.insert(item, choice);
            let alternative = (0..items[other].candidates.len()).find(|&alternative| {
                alternative != previous
                    && conflicts(&chosen, &items[other].candidates[alternative], Some(other))
                        .is_empty()
            });
            if let Some(alternative) = alternative {
                chosen.insert(other, alternative);
                break;
            }
            chosen.remove(&item);
            chosen.insert(other, previous);
        }
    }
    let mut placement = LabelPlacement::default();
    for (index, item) in items.into_iter().enumerate() {
        match chosen.get(&index) {
            Some(&choice) => {
                let candidate = &item.candidates[choice];
                let shape = &item.shapes[candidate.shape];
                placement.penalty += candidate.penalty;
                placement.placed.push(PlacedLabel {
                    lines: shape.lines.clone(),
                    technology: shape.technology.clone(),
                    edge: candidate.edge,
                    label_box: candidate.label_box,
                    along_horizontal: candidate.along_horizontal,
                    penalty: candidate.penalty,
                    fan: item.fan,
                    fan_cover: (item.on_fan_trunk && item.has_root).then_some((candidate.fan_cover, item.routed)),
                });
            }
            None => placement.missing.push(MissingLabel {
                text: item.text,
                edges: item.edges,
            }),
        }
    }
    placement
}

/// Straight pieces of a fan's root: the path all routed relations of the fan share, from the shared node's port to
/// the first branch.
fn root_runs(router: &Router, edges: &[usize], outgoing: bool) -> Vec<RouteRun> {
    let grid = &router.grid;
    // Paths from the shared node's port outward.
    let paths: Vec<Vec<usize>> = edges
        .iter()
        .filter_map(|&edge| router.routes[edge].as_ref())
        .map(|route| {
            let mut path = route.crossings.clone();
            if !outgoing {
                path.reverse();
            }
            path
        })
        .collect();
    let Some(first) = paths.first() else {
        return Vec::new();
    };
    let shared = (0..first.len())
        .take_while(|&index| paths.iter().all(|path| path.get(index) == Some(&first[index])))
        .count();
    let mut root: Vec<usize> = first[..shared].to_vec();
    if !outgoing {
        root.reverse();
    }
    let mut runs: Vec<RouteRun> = Vec::new();
    let mut last_step = None;
    for pair in root.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let step = b as isize - a as isize;
        let (bx, by) = grid.crossing_position(b);
        if last_step == Some(step) {
            let run = runs.last_mut().expect("piece exists");
            run.x1 = bx as f64;
            run.y1 = by as f64;
        } else {
            let (ax, ay) = grid.crossing_position(a);
            runs.push(RouteRun {
                x0: ax as f64,
                y0: ay as f64,
                x1: bx as f64,
                y1: by as f64,
                horizontal: a.abs_diff(b) == 1,
                shared: paths.len() > 1,
            });
            last_step = Some(step);
        }
    }
    runs
}

/// Routes of a fan share at least one segment: the fan has a trunk.
fn fan_has_trunk(router: &Router, edges: &[usize]) -> bool {
    let mut seen = HashSet::new();
    for &edge in edges {
        let Some(route) = &router.routes[edge] else {
            continue;
        };
        let mut own = HashSet::new();
        for pair in route.crossings.windows(2) {
            own.insert((pair[0].min(pair[1]), pair[0].max(pair[1])));
        }
        for segment in own {
            if !seen.insert(segment) {
                return true;
            }
        }
    }
    false
}
