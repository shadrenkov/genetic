//! Candidate evaluation: genes → grid → routes → fork alignment → labels → score.
//! Routes are laid by hub routing (hubs, hub_paths, rails); the router marks the grid as occupied by them.
//! A child with the same grid takes the parent's hub paths for untouched relations and lays all
//! relations onto rails anew.

use crate::fans::{FanBlockGeometry, label_corridor_needs, plan_fan_blocks};
use crate::files::{HubPathRecord, RouteRecord, RoutingRecord};
use crate::genes::{AvoidedSides, Genes, RoutingOrder};
use crate::graph::DiagramGraph;
use crate::grid::{CorridorNeeds, build_rail_grid};
use crate::hub_paths::{HubPath, HubRequest, HubTarget, HubUsage, find_hub_path};
use crate::hubs::HubGraph;
use crate::labels::{LabelPlacement, place_labels};
use crate::rails::{End, Realized, realize};
use crate::random::Random;
use crate::router::{Route, Router, RouterParameters, TrunkGoal, straight_line_crossings};
use crate::score::{Score, finish_score, score_routing};
use crate::settings::Settings;
use crate::sizes::RailSizes;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Everything evaluation needs: graph, sizes, settings. One per search, shared by threads.
pub struct EvaluationContext<'a> {
    pub graph: &'a DiagramGraph,
    pub sizes: &'a RailSizes,
    pub settings: &'a Settings,
    pub router_parameters: RouterParameters,
    /// Smallest possible label contribution to the score: each label gets the largest bonus for piece length.
    /// Minus infinity if settings allow other negative costs: then there is no cut-off.
    pub label_floor: f64,
}

impl<'a> EvaluationContext<'a> {
    pub fn new(
        graph: &'a DiagramGraph,
        sizes: &'a RailSizes,
        settings: &'a Settings,
    ) -> EvaluationContext<'a> {
        EvaluationContext {
            graph,
            sizes,
            settings,
            router_parameters: RouterParameters::new(&settings.score, sizes),
            label_floor: label_floor(graph, settings),
        }
    }
}

/// Lower bound of the `labels` and `labelMissing` terms. A label's cost is a sum of non-negative place costs
/// minus a piece-length bonus of at most long_run; a missing label is a non-negative penalty.
fn label_floor(graph: &DiagramGraph, settings: &Settings) -> f64 {
    let labels = &settings.labels;
    let label_costs = &labels.costs;
    let costs = &settings.score.costs;
    let nonnegative = [
        label_costs.horizontal,
        label_costs.vertical,
        label_costs.center,
        label_costs.source,
        label_costs.target,
        label_costs.below,
        label_costs.overhang_per_rail,
        label_costs.extra_line,
        labels.costs.ambiguity,
        costs.label,
        costs.label_missing,
        costs.fan_label_leaf,
    ];
    if nonnegative.iter().any(|&value| !(value >= 0.0)) {
        return f64::NEG_INFINITY;
    }
    let items = graph.edges.iter().filter(|edge| edge.has_label()).count()
        + graph
            .fans
            .iter()
            .filter(|fan| fan.label.is_some() || fan.technology.is_some())
            .count();
    -(items as f64) * labels.long_run.max(0.0) * label_costs.length_bonus.max(0.0) * costs.label
}

/// The price of a fan's shared label off the root, in label penalty units, for the order of label candidates.
pub fn off_root_bias(settings: &Settings) -> f64 {
    let costs = &settings.score.costs;
    if costs.fan_label_leaf > 0.0 && costs.label > 0.0 { costs.fan_label_leaf / costs.label } else { 0.0 }
}

/// Full evaluation: grid and occupancy in the router, labels, score.
pub struct Evaluation<'a> {
    pub router: Router<'a>,
    /// Hub paths of relations when routing over hubs.
    pub hub_paths: Vec<Option<HubPath>>,
    pub labels: LabelPlacement,
    pub score: Score,
    pub failed_edges: Vec<usize>,
    /// Relations routed with the split at the source, sorted: the set of the genes, or a wider one the second
    /// routing chose. Whoever keeps the layout writes it into the genes.
    pub split_at_source: Vec<usize>,
}

/// Light evaluation summary for the search: grid lines, routes and the score with the worst defects.
/// Enough for mutations and route reuse by a child.
#[derive(Debug, Clone)]
pub struct EvaluationSummary {
    pub grid_width: usize,
    pub grid_height: usize,
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub routes: Vec<Option<Route>>,
    pub hub_paths: Vec<Option<HubPath>>,
    pub score: Score,
    /// Relations routed with the split at the source: the genes of the kept layout take this set.
    pub split_at_source: Vec<usize>,
}

impl EvaluationSummary {
    /// Grid and routes for the layout file.
    pub fn routing_record(&self, graph: &DiagramGraph) -> RoutingRecord {
        RoutingRecord {
            grid_width: self.grid_width,
            grid_height: self.grid_height,
            column_starts: self.column_starts.clone(),
            row_starts: self.row_starts.clone(),
            routes: self
                .routes
                .iter()
                .flatten()
                .map(|route| RouteRecord {
                    edge: graph.edges[route.edge].id.clone(),
                    source_side: route.source_port_key.1,
                    source_offset: route.source_port_key.2,
                    target_side: route.target_port_key.1,
                    target_offset: route.target_port_key.2,
                    points: route.points.iter().map(|&(x, y)| [x, y]).collect(),
                })
                .collect(),
            hub_paths: self
                .hub_paths
                .iter()
                .enumerate()
                .filter_map(|(edge, path)| {
                    let path = path.as_ref()?;
                    let target = path.target_key?;
                    Some(HubPathRecord {
                        edge: graph.edges[edge].id.clone(),
                        source_side: path.source_key.1,
                        source_offset: path.source_key.2,
                        target_side: target.1,
                        target_offset: target.2,
                        steps: path.steps.iter().map(|&(hub, step)| [hub, step]).collect(),
                    })
                })
                .collect(),
            split_at_source: Vec::new(),
        }
    }

    /// Summary from a layout file: routes for reuse, no score. Relations missing
    /// from the spec are skipped; so is a route with a diagonal segment or outside the grid.
    pub fn from_routing_record(graph: &DiagramGraph, record: &RoutingRecord) -> EvaluationSummary {
        let edge_index: HashMap<&str, usize> = graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| (edge.id.as_str(), index))
            .collect();
        let width = record.grid_width as i32;
        let height = record.grid_height as i32;
        let mut routes: Vec<Option<Route>> = vec![None; graph.edges.len()];
        for saved in &record.routes {
            let Some(&edge) = edge_index.get(saved.edge.as_str()) else {
                continue;
            };
            let points: Vec<(i32, i32)> = saved.points.iter().map(|&[x, y]| (x, y)).collect();
            let inside = points
                .iter()
                .all(|&(x, y)| x >= 0 && y >= 0 && x < width && y < height);
            let orthogonal = points
                .windows(2)
                .all(|pair| pair[0].0 == pair[1].0 || pair[0].1 == pair[1].1);
            if points.len() < 2 || !inside || !orthogonal {
                continue;
            }
            let mut crossings =
                vec![points[0].1 as usize * record.grid_width + points[0].0 as usize];
            for pair in points.windows(2) {
                crossings.extend(straight_line_crossings(pair[0], pair[1], record.grid_width));
            }
            let data = &graph.edges[edge];
            routes[edge] = Some(Route {
                edge,
                group: data.group,
                // adopt fills in port indexes by keys.
                source_port: 0,
                target_port: 0,
                source_port_key: (data.source, saved.source_side, saved.source_offset),
                target_port_key: (data.target, saved.target_side, saved.target_offset),
                source_side: saved.source_side,
                target_side: saved.target_side,
                bends: points.len() - 2,
                length: crossings.len() - 1,
                crossings,
                points,
            });
        }
        let mut hub_paths: Vec<Option<HubPath>> = vec![None; graph.edges.len()];
        for saved in &record.hub_paths {
            let Some(&edge) = edge_index.get(saved.edge.as_str()) else {
                continue;
            };
            let data = &graph.edges[edge];
            // rebind fills in port indexes by keys.
            hub_paths[edge] = Some(HubPath {
                source_port: 0,
                target_port: None,
                source_key: (data.source, saved.source_side, saved.source_offset),
                target_key: Some((data.target, saved.target_side, saved.target_offset)),
                steps: saved.steps.iter().map(|&[hub, step]| (hub, step)).collect(),
            });
        }
        EvaluationSummary {
            grid_width: record.grid_width,
            grid_height: record.grid_height,
            column_starts: record.column_starts.clone(),
            row_starts: record.row_starts.clone(),
            routes,
            hub_paths,
            score: Score::default(),
            split_at_source: Vec::new(),
        }
    }
}

/// How many worst defects the summary keeps for mutations.
const SUMMARY_DEFECTS: usize = 16;

impl Evaluation<'_> {
    pub fn summary(&self) -> EvaluationSummary {
        let mut score = self.score.clone();
        score.defects.truncate(SUMMARY_DEFECTS);
        EvaluationSummary {
            grid_width: self.router.grid.width,
            grid_height: self.router.grid.height,
            column_starts: self.router.grid.column_starts.clone(),
            row_starts: self.router.grid.row_starts.clone(),
            routes: self.router.routes.clone(),
            hub_paths: self.hub_paths.clone(),
            score,
            split_at_source: self.split_at_source.clone(),
        }
    }
}

/// Routing unit: a whole fan block or a single relation.
enum RoutingUnit {
    FanBlock(usize),
    Edge(usize),
}

/// Inheritance counters for profiling, kept when GENETIC_STATS is set: children with a parent, of them on the
/// parent's lattice; relations the child keeps, of them laid on the parent's path; relations the move reroutes.
pub mod stats {
    use std::sync::atomic::{AtomicUsize, Ordering};
    pub static CHILDREN: AtomicUsize = AtomicUsize::new(0);
    pub static SAME_LATTICE: AtomicUsize = AtomicUsize::new(0);
    pub static KEPT: AtomicUsize = AtomicUsize::new(0);
    pub static INHERITED: AtomicUsize = AtomicUsize::new(0);
    pub static CHANGED: AtomicUsize = AtomicUsize::new(0);
    pub fn enabled() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("GENETIC_STATS").is_some())
    }
    pub fn add(counter: &AtomicUsize, value: usize) {
        if enabled() {
            counter.fetch_add(value, Ordering::Relaxed);
        }
    }
    /// Children the moves built and checked for validity: valid as built, valid after a flow repair, dropped as
    /// invalid.
    pub static BUILT_VALID: AtomicUsize = AtomicUsize::new(0);
    pub static BUILT_REPAIRED: AtomicUsize = AtomicUsize::new(0);
    pub static BUILT_INVALID: AtomicUsize = AtomicUsize::new(0);
    /// Validity counters since the last take, reset to zero: valid, repaired, invalid.
    pub fn take_built() -> [usize; 3] {
        [&BUILT_VALID, &BUILT_REPAIRED, &BUILT_INVALID].map(|counter| counter.swap(0, Ordering::Relaxed))
    }
    /// Counters since the last take, reset to zero.
    pub fn take() -> [usize; 5] {
        [&CHILDREN, &SAME_LATTICE, &KEPT, &INHERITED, &CHANGED].map(|counter| counter.swap(0, Ordering::Relaxed))
    }
}

pub fn evaluate<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
) -> Evaluation<'a> {
    evaluate_within(context, genes, parent, f64::INFINITY)
        .expect("without a bound the candidate is never cut off")
}

/// Evaluation with a bound: if the score without labels plus their smallest contribution is surely above the bound,
/// labels and the full score are skipped — None. A rounding reserve keeps the bound strict.
pub fn evaluate_within<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
) -> Option<Evaluation<'a>> {
    // The set is a gene: a child has it from its parent, a layout file from the layout it was found with.
    let inherited: Vec<usize> = genes.split_at_source.clone();
    let first = evaluate_once(context, genes, parent, limit, &inherited)?;
    if !context.settings.routing.split_at_source || first.labels.missing.is_empty() {
        return Some(first);
    }
    // A label without a place on a relation that shares its exit with other labelled relations: all of them are
    // routed anew with the split at the source, where each keeps a piece of its own. The cheaper layout stays.
    let edges = &context.graph.edges;
    let mut split: Vec<usize> = inherited.clone();
    for missing in first.labels.missing.iter().filter(|missing| missing.edges.len() == 1) {
        let lost = missing.edges[0];
        let siblings: Vec<usize> = (0..edges.len())
            .filter(|&other| edges[other].source == edges[lost].source && edges[other].has_label())
            .collect();
        if siblings.iter().any(|&other| edges[other].group != edges[lost].group) {
            split.extend(siblings);
        }
    }
    split.sort_unstable();
    split.dedup();
    if split == inherited {
        return Some(first);
    }
    match evaluate_once(context, genes, None, f64::INFINITY, &split) {
        Some(second) if second.score.total < first.score.total => Some(second),
        _ => Some(first),
    }
}

/// One evaluation with a given set of relations that split at their source.
fn evaluate_once<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
    split_at_source: &[usize],
) -> Option<Evaluation<'a>> {
    let graph = context.graph;
    let sizes = context.sizes;
    let settings = context.settings;
    // Fan blocks: geometry and spine room in corridors before the grid is built.
    let mut fan_plan = plan_fan_blocks(graph, genes, sizes, settings);
    if settings.routing.strict_sides && !graph.strict_fans.is_empty() {
        let (columns, rows) = crate::flows::strict_trunk_needs(graph, genes, sizes.port_straight);
        for (needs, trunks) in [(&mut fan_plan.column_corridor_rails, columns), (&mut fan_plan.row_corridor_rails, rows)] {
            for (corridor, rails) in trunks {
                let need = needs.entry(corridor).or_insert(0);
                *need = (*need).max(rails);
            }
        }
    }
    let label_needs = label_corridor_needs(graph, genes, sizes, settings, &fan_plan.blocks);
    let needs = CorridorNeeds {
        fan_column_rails: &fan_plan.column_corridor_rails,
        fan_row_rails: &fan_plan.row_corridor_rails,
        label_column_rails: &label_needs,
        extra_over_room: settings.routing.extra_rails_over_room,
    };
    let grid = build_rail_grid(graph, genes, &needs, sizes);
    let mut router = Router::new(graph, grid, &context.router_parameters);
    router.split_at_source = split_at_source.iter().copied().collect();
    let mut random = Random::new(genes.routing_seed);
    let mut units = Vec::new();
    let mut seen_fans = HashSet::new();
    for edge in routing_order(graph, genes, &mut random) {
        match graph.edges[edge]
            .fan
            .filter(|fan| fan_plan.blocks.contains_key(fan))
        {
            Some(fan) => {
                if seen_fans.insert(fan) {
                    units.push(RoutingUnit::FanBlock(fan));
                }
            }
            None => units.push(RoutingUnit::Edge(edge)),
        }
    }
    // The parent's hub paths are taken for untouched relations, rail placement is done anew.
    let same_lattice = parent.is_some_and(|parent| {
        router.grid.same_lines_as(
            parent.grid_width,
            parent.grid_height,
            &parent.column_starts,
            &parent.row_starts,
        )
    });
    let changed = with_block_neighbours(graph, &fan_plan.blocks, genes.changed_edges.iter().copied().collect());
    if parent.is_some() {
        stats::add(&stats::CHILDREN, 1);
        stats::add(&stats::SAME_LATTICE, same_lattice as usize);
        stats::add(&stats::CHANGED, changed.len());
    }
    // On another lattice the parent's paths move with the cells: a removed column or row shifts hubs by two bands.
    let shifted = !same_lattice && settings.routing.inherit_shifted;
    let inherited_paths = parent
        .filter(|_| same_lattice || shifted)
        .map(|parent| &parent.hub_paths);
    let parent_hub_width = parent.map_or(0, |parent| parent.column_starts.len() * 2 + 1);
    let mut failed_edges = Vec::new();
    let mut hub_paths: Vec<Option<HubPath>> = vec![None; graph.edges.len()];
    let hubs = HubGraph::build(
        &router.grid,
        sizes.node_width,
        sizes.node_height,
        sizes.min_run,
        (0..graph.real_nodes)
            .map(|node| (genes.column[node] as usize, genes.row[node] as usize, sizes.span_of(node) as usize)),
    );
    let mut usage = HubUsage::new(&hubs);
    let tries = settings.routing.hub_paths;
    for unit in &units {
        match unit {
            RoutingUnit::FanBlock(fan) => {
                let block = fan_plan.blocks[fan];
                let trunk_path = RefCell::new(None);
                let find = |router: &Router, goal: &TrunkGoal| {
                    let (path, trunk) = trunk_by_hubs(router, &hubs, &usage, goal, tries)?;
                    *trunk_path.borrow_mut() = Some(path);
                    Some(trunk)
                };
                let routed = router.route_fan_block(
                    *fan,
                    block.facing_side,
                    block.spine_offset,
                    sizes.node_width,
                    sizes.node_height,
                    &find,
                );
                if !routed {
                    failed_edges.extend(graph.fans[*fan].edges.iter().copied());
                } else if let Some(path) = trunk_path.into_inner() {
                    usage.occupy(&hubs, &path, graph.edges[graph.fans[*fan].edges[0]].group);
                }
            }
            RoutingUnit::Edge(edge) => {
                // A relation of a strict fan keeps the fan's sides: they outrank the sides the search forbids.
                let strict = if settings.routing.strict_sides {
                    crate::flows::strict_avoided_sides(graph, genes, *edge)
                } else {
                    None
                };
                let avoided = strict.as_ref().or_else(|| genes.avoided_sides.get(edge));
                if parent.is_some() && !changed.contains(edge) {
                    stats::add(&stats::KEPT, 1);
                }
                let inherited = inherited_paths
                    .and_then(|paths| paths[*edge].as_ref())
                    .filter(|_| !changed.contains(edge))
                    .and_then(|path| {
                        if shifted {
                            path.translated(
                                parent_hub_width,
                                hubs.width(),
                                hubs.height(),
                                (2 * genes.shift.0, 2 * genes.shift.1),
                            )
                        } else {
                            Some(path.clone())
                        }
                    })
                    .and_then(|path| path.rebind(&router, &hubs));
                // Fallback move: without forbidden sides.
                let path = inherited
                    .and_then(
                        |path| match realize(&router, &hubs, &path, *edge, End::Port) {
                            Realized::Route(route) => {
                                usage.occupy(&hubs, &path, route.group);
                                router.commit(route);
                                stats::add(&stats::INHERITED, 1);
                                Some(path)
                            }
                            _ => None,
                        },
                    )
                    .or_else(|| {
                        route_by_hubs(&mut router, &hubs, &mut usage, *edge, avoided, strict.is_some(), tries)
                    })
                    .or_else(|| {
                        // The sides of a strict fan are a rule, not a wish: no route by other sides.
                        avoided.filter(|_| strict.is_none()).and_then(|_| {
                            route_by_hubs(&mut router, &hubs, &mut usage, *edge, None, strict.is_some(), tries)
                        })
                    });
                if path.is_none() {
                    failed_edges.push(*edge);
                }
                hub_paths[*edge] = path;
            }
        }
    }
    realign_splits(&mut router, graph, &fan_plan.blocks);
    let routing_score = score_routing(graph, genes, &router.grid, &router, &settings.score);
    let margin = 1e-6 * (1.0 + limit.abs());
    if routing_score.bound() + context.label_floor > limit + margin {
        return None;
    }
    let labels = place_labels(graph, &router, sizes, &settings.labels, off_root_bias(settings), &genes.split_fans);
    let score = finish_score(routing_score, graph, &labels, &settings.score);
    Some(Evaluation {
        router,
        hub_paths,
        labels,
        score,
        failed_edges,
        split_at_source: split_at_source.to_vec(),
    })
}

/// Relations routed anew, widened around the fan blocks a move touched. A block never inherits: it is routed anew,
/// after the single relations standing before it in the routing order, and those would keep the parent's paths laid
/// when the block stood elsewhere or was not a block at all — into the port its trunk now needs at the shared node,
/// or into a target port facing the spine. So once one relation of a block is routed anew, every relation of its
/// shared node and of its targets is routed anew with it.
fn with_block_neighbours(
    graph: &DiagramGraph,
    fan_blocks: &BTreeMap<usize, FanBlockGeometry>,
    mut changed: HashSet<usize>,
) -> HashSet<usize> {
    if changed.is_empty() {
        return changed;
    }
    for &fan in fan_blocks.keys() {
        let fan_data = &graph.fans[fan];
        if !fan_data.edges.iter().any(|edge| changed.contains(edge)) {
            continue;
        }
        let nodes: Vec<usize> = std::iter::once(fan_data.common_node).chain(fan_data.members.iter().copied()).collect();
        changed.extend(graph.edges_touching(&nodes));
    }
    changed
}

/// Forks on neighbouring rails: a relation routed earlier did not know a later one's turn. A relation going
/// straight moves its turn onto the fork rail; failing that, the neighbour moves its turn onto this one's rail.
/// Relations of fan blocks are left alone: their forks are set by the spine.
fn realign_splits(
    router: &mut Router,
    graph: &DiagramGraph,
    fan_blocks: &BTreeMap<usize, FanBlockGeometry>,
) {
    let in_block = |edge: usize| {
        graph.edges[edge]
            .fan
            .is_some_and(|fan| fan_blocks.contains_key(&fan))
    };
    let mut tried = HashSet::new();
    loop {
        let Some(split) = router.offset_splits().into_iter().find(|split| {
            !tried.contains(&(split.straight_edge, split.turning_edge, split.from_source))
        }) else {
            break;
        };
        tried.insert((split.straight_edge, split.turning_edge, split.from_source));
        let straight_moved = !in_block(split.straight_edge)
            && router.slide_bend(
                split.straight_edge,
                split.bend,
                split.fork,
                split.from_source,
            );
        if !straight_moved && !in_block(split.turning_edge) {
            router.slide_bend(
                split.turning_edge,
                split.fork,
                split.bend,
                split.from_source,
            );
        }
    }
}

/// Relation over the hub graph: path, rail placement; an edge without room is closed and the next path is searched.
fn route_by_hubs(
    router: &mut Router,
    hubs: &HubGraph,
    usage: &mut HubUsage,
    edge: usize,
    avoided: Option<&AvoidedSides>,
    own_trunk: bool,
    tries: usize,
) -> Option<HubPath> {
    let data = &router.graph().edges[edge];
    let request = HubRequest {
        edge,
        start_node: data.source,
        outgoing: true,
        target: HubTarget::Node(data.target),
        avoided,
        own_trunk,
    };
    let mut closed = HashSet::new();
    for _ in 0..tries.max(1) {
        let path = find_hub_path(router, hubs, usage, &request, &closed)?;
        match realize(router, hubs, &path, edge, End::Port) {
            Realized::Route(route) => {
                usage.occupy(hubs, &path, route.group);
                router.commit(route);
                return Some(path);
            }
            Realized::Closed(Some(step)) if closed.insert(step) => {}
            _ => return None,
        }
    }
    None
}

/// Fan trunk over hubs: path from the shared node side to the target-side hub at the spine, placement until it
/// meets the spine. Returns the hub path and the trunk — the shared node's port and crossings.
fn trunk_by_hubs(
    router: &Router,
    hubs: &HubGraph,
    usage: &HubUsage,
    goal: &TrunkGoal,
    tries: usize,
) -> Option<(HubPath, (usize, Vec<usize>))> {
    let graph = router.graph();
    let fan = graph.edges[goal.edge].fan.expect("fan relation");
    let members = &graph.fans[fan].members;
    // Hubs at the spine: hubs on target sides facing the spine — the spine band is there.
    let vertical = goal.x0 == goal.x1;
    let target_hubs: Vec<usize> = members
        .iter()
        .flat_map(|&member| (0..4).map(move |side| (member, side)))
        .filter(|&(member, side)| {
            let hub = hubs.side_hub(member, side);
            let lane = hubs.lane_of_step(hub, if vertical { 1 } else { 0 });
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
        avoided: None,
        own_trunk: false,
    };
    let mut closed = HashSet::new();
    for _ in 0..tries.max(1) {
        let path = find_hub_path(router, hubs, usage, &request, &closed)?;
        match realize(router, hubs, &path, goal.edge, End::Spine(goal)) {
            Realized::Trunk(port, crossings) => return Some((path, (port, crossings))),
            Realized::Closed(Some(step)) if closed.insert(step) => {}
            _ => return None,
        }
    }
    None
}

/// Routing order by the genes' strategy. Relations of one fan go together, from the farthest target to the nearest.
pub fn routing_order(graph: &DiagramGraph, genes: &Genes, random: &mut Random) -> Vec<usize> {
    let distance = |edge: usize| {
        let edge = &graph.edges[edge];
        (genes.row[edge.source] - genes.row[edge.target]).abs()
            + (genes.column[edge.source] - genes.column[edge.target]).abs()
    };
    let degree = |edge: usize| {
        let edge = &graph.edges[edge];
        [edge.source, edge.target]
            .iter()
            .map(|&node| graph.outgoing_edges[node].len() + graph.incoming_edges[node].len())
            .sum::<usize>()
    };
    let noise: Vec<f64> = (0..graph.edges.len())
        .map(|_| random.next_fraction() * 0.5)
        .collect();
    let key = |edge: usize| -> f64 {
        let data = &graph.edges[edge];
        let in_fan = data.fan.is_some();
        match genes.routing_order {
            RoutingOrder::PrimaryFirst => {
                (if data.primary { 0.0 } else { 100.0 })
                    + (if in_fan { 0.0 } else { 10.0 })
                    + distance(edge) as f64 * 0.1
                    + noise[edge]
            }
            RoutingOrder::FansFirst => {
                (if in_fan { 0.0 } else { 100.0 })
                    + (if data.primary { 0.0 } else { 10.0 })
                    + distance(edge) as f64 * 0.1
                    + noise[edge]
            }
            RoutingOrder::LongFirst => -(distance(edge) as f64) + noise[edge],
            RoutingOrder::DegreeFirst => -(degree(edge) as f64) + noise[edge],
            RoutingOrder::Random => noise[edge] * 100.0,
        }
    };
    let mut sorted: Vec<usize> = (0..graph.edges.len()).collect();
    sorted.sort_by(|&first, &second| key(first).total_cmp(&key(second)));
    let mut out = Vec::new();
    let mut seen_fans = HashSet::new();
    for edge in sorted {
        match graph.edges[edge].fan {
            None => out.push(edge),
            Some(fan) => {
                if !seen_fans.insert(fan) {
                    continue;
                }
                let mut members = graph.fans[fan].edges.clone();
                members.sort_by_key(|&member| std::cmp::Reverse(distance(member)));
                out.extend(members);
            }
        }
    }
    out
}
