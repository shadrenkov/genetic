//! Candidate evaluation: genes → slot layout → routes → fork alignment → labels → score.
//! Routes are laid by hub routing (hubs); the router marks the slot layout as occupied by them.
//! A child with the same slot layout takes the parent's hub paths for untouched relations and lays all
//! relations onto rails anew.

use crate::bundles::{FanBlockGeometry, label_corridor_needs, plan_fan_blocks};
use crate::files::{HubPathRecord, RouteRecord, RoutingRecord};
use crate::genes::{Genes, RoutingOrder};
use crate::graph::DiagramGraph;
use crate::slots::{CorridorNeeds, PortPlaces, build_slot_layout};
use crate::hubs::{HubGraph, HubPath, HubUsage, NO_SHAPE, SingleRouting, route_fan_tree, tree_fans, trunk_by_hubs};
use crate::labels::{LabelPlacement, place_labels};
use crate::random::Random;
use crate::router::{Route, Router, RouterParameters, TrunkGoal, polyline_crossings};
use crate::score::{Score, finish_score, score_routing};
use crate::settings::Settings;
use crate::sizes::RailSizes;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use crate::hashing::{HashMap, HashSet};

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
            router_parameters: RouterParameters::new(graph, sizes, settings),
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
        costs.fan_label_off_trunk,
    ];
    if nonnegative.iter().chain(&costs.label_relaxed).any(|&value| !(value >= 0.0)) {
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

/// The price of a fan's shared label off the trunk, in label penalty units, for the order of label candidates.
/// How many labels find no strict place among the routes of a router, placed as for the score (`place_labels`): none,
/// or only one of a relaxed tier.
pub(crate) fn labels_missing<'a>(graph: &'a DiagramGraph, sizes: &'a RailSizes, settings: &'a Settings, split_fans: &'a [usize]) -> impl Fn(&Router) -> usize + 'a {
    move |router| {
        let labels = place_labels(graph, router, sizes, &settings.labels, off_trunk_bias(settings), split_fans);
        labels.missing.len() + labels.relaxed.len()
    }
}

pub fn off_trunk_bias(settings: &Settings) -> f64 {
    let costs = &settings.score.costs;
    if costs.fan_label_off_trunk > 0.0 && costs.label > 0.0 { costs.fan_label_off_trunk / costs.label } else { 0.0 }
}

/// Full evaluation: slot layout and occupancy in the router, labels, score.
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
    /// Hub sides of the fans routed as one tree: the genes' sides, with the side each tree chose when its genes had
    /// none. Whoever keeps the layout writes them into the genes.
    pub fan_hub_sides: BTreeMap<usize, u8>,
    /// Rails added to the corridors: the genes' own, or more where rails on demand widened corridors for a
    /// relation or a label that found no room. Whoever keeps the layout writes them into the genes.
    pub extra_column_rails: Vec<i32>,
    pub extra_row_rails: Vec<i32>,
}

/// Light evaluation summary for the search: the lines of the slot layout, routes and the score with the worst defects.
/// Enough for mutations and route reuse by a child.
#[derive(Debug, Clone)]
pub struct EvaluationSummary {
    pub width_rails: usize,
    pub height_rails: usize,
    pub column_starts: Vec<i32>,
    pub row_starts: Vec<i32>,
    pub routes: Vec<Option<Route>>,
    pub hub_paths: Vec<Option<HubPath>>,
    pub score: Score,
    /// Relations routed with the split at the source: the genes of the kept layout take this set.
    pub split_at_source: Vec<usize>,
    /// Hub sides of the fans routed as one tree: the genes of the kept layout take them.
    pub fan_hub_sides: BTreeMap<usize, u8>,
    /// Rails added to the corridors, widened on demand: the genes of the kept layout take them.
    pub extra_column_rails: Vec<i32>,
    pub extra_row_rails: Vec<i32>,
    /// The routing order and seed of the best of several routings of a child (`search.composition_orders`), when not
    /// the genes' own: the genes of the kept layout take them. None — the genes' own.
    pub routing: Option<(crate::genes::RoutingOrder, u32)>,
}

impl EvaluationSummary {
    /// Slot layout and routes for the layout file.
    pub fn routing_record(&self, graph: &DiagramGraph) -> RoutingRecord {
        RoutingRecord {
            width_rails: self.width_rails,
            height_rails: self.height_rails,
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
        }
    }

    /// Summary from a layout file: routes for reuse, no score. Relations missing
    /// from the spec are skipped; so is a route with a diagonal segment or outside the slot layout.
    pub fn from_routing_record(graph: &DiagramGraph, record: &RoutingRecord) -> EvaluationSummary {
        let edge_index: HashMap<&str, usize> = graph
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| (edge.id.as_str(), index))
            .collect();
        let width = record.width_rails as i32;
        let height = record.height_rails as i32;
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
            let crossings = polyline_crossings(&points, record.width_rails);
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
            width_rails: record.width_rails,
            height_rails: record.height_rails,
            column_starts: record.column_starts.clone(),
            row_starts: record.row_starts.clone(),
            routes,
            hub_paths,
            score: Score::default(),
            split_at_source: Vec::new(),
            fan_hub_sides: BTreeMap::new(),
            extra_column_rails: Vec::new(),
            extra_row_rails: Vec::new(),
            routing: None,
        }
    }
}

/// How many worst defects the summary keeps for mutations.
const SUMMARY_DEFECTS: usize = 16;

impl Evaluation<'_> {
    pub fn summary(self) -> EvaluationSummary {
        let mut score = self.score;
        score.defects.truncate(SUMMARY_DEFECTS);
        let slots = self.router.slots;
        EvaluationSummary {
            width_rails: slots.width,
            height_rails: slots.height,
            column_starts: slots.column_starts,
            row_starts: slots.row_starts,
            routes: self.router.routes,
            hub_paths: self.hub_paths,
            score,
            split_at_source: self.split_at_source,
            fan_hub_sides: self.fan_hub_sides,
            extra_column_rails: self.extra_column_rails,
            extra_row_rails: self.extra_row_rails,
            routing: None,
        }
    }
}

/// Routing unit: a whole fan block, a loose fan routed as one tree, or a single relation.
enum RoutingUnit {
    FanBlock(usize),
    FanTree(usize),
    Edge(usize),
}

/// Inheritance counters for profiling, kept when GENETIC_STATS is set: children with a parent, of them on the
/// parent's slot layout; relations the child keeps, of them laid on the parent's path; relations the move reroutes.
/// Then the passes of an evaluation and the CPU time of its phases, the meter of the search's speed.
pub mod stats {
    use cpu_time::ThreadTime;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;
    pub static CHILDREN: AtomicUsize = AtomicUsize::new(0);
    pub static SAME_LAYOUT: AtomicUsize = AtomicUsize::new(0);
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
        [&CHILDREN, &SAME_LAYOUT, &KEPT, &INHERITED, &CHANGED].map(|counter| counter.swap(0, Ordering::Relaxed))
    }

    /// Passes of `evaluate_once`: every pass, those cut off by the bound, the second passes with the split at the
    /// source, the passes on genes widened by rails on demand, the routings started anew for a band no corridor held.
    pub static PASSES: AtomicUsize = AtomicUsize::new(0);
    pub static CUT_OFF: AtomicUsize = AtomicUsize::new(0);
    pub static SPLIT_PASSES: AtomicUsize = AtomicUsize::new(0);
    pub static WIDENINGS: AtomicUsize = AtomicUsize::new(0);
    pub static BAND_REROUTES: AtomicUsize = AtomicUsize::new(0);
    /// Bands routed as lines in the pass that lost them (`routing.bands_in_one_pass`).
    pub static BAND_LINES: AtomicUsize = AtomicUsize::new(0);
    /// Routings of one evaluation, the corridors where a relation got stuck widened by a rail and the relations laid
    /// already kept on their hub paths (`routing.line_rails_rounds`).
    pub static LINE_RAIL_ROUNDS: AtomicUsize = AtomicUsize::new(0);
    /// Fan blocks that found no routing as a block and had their relations routed one by one.
    pub static BLOCK_LINES: AtomicUsize = AtomicUsize::new(0);
    /// Layouts a chain met again and took from the cache of the chains (`search.chain_cache_size`).
    pub static CHAIN_HITS: AtomicUsize = AtomicUsize::new(0);
    /// Routed layouts — a pass with its rounds of rails —, those with an unrouted relation after the first routing,
    /// and those with one at the end.
    pub static ROUTED: AtomicUsize = AtomicUsize::new(0);
    pub static UNROUTED_FIRST: AtomicUsize = AtomicUsize::new(0);
    pub static UNROUTED_LAST: AtomicUsize = AtomicUsize::new(0);
    /// Routes into a port with lanes checked against their room, and those refused: the room was not free
    /// (`routing.lane_room`).
    pub static LANE_CHECKS: AtomicUsize = AtomicUsize::new(0);
    pub static LANE_REFUSALS: AtomicUsize = AtomicUsize::new(0);

    /// A phase of `evaluate_once`, in the order they run.
    #[derive(Clone, Copy)]
    pub enum Phase {
        /// The fan plan, the corridor needs, the slot layout and the router.
        Slots,
        /// The hub graph and its usage table.
        Hubs,
        /// Every routing unit, with the routings started anew for bands.
        Routing,
        /// The forks realigned and the routing score.
        Score,
        /// The labels and the final score; a pass cut off by the bound has none.
        Labels,
    }

    impl Phase {
        pub const ALL: [Phase; 5] = [Phase::Slots, Phase::Hubs, Phase::Routing, Phase::Score, Phase::Labels];
        pub fn name(self) -> &'static str {
            match self {
                Phase::Slots => "slots",
                Phase::Hubs => "hubs",
                Phase::Routing => "routing",
                Phase::Score => "score",
                Phase::Labels => "labels",
            }
        }
    }

    /// CPU nanoseconds of the evaluating threads by phase, summed over threads.
    static PHASE_NANOS: [AtomicU64; Phase::ALL.len()] = [const { AtomicU64::new(0) }; Phase::ALL.len()];
    /// CPU nanoseconds of the evaluations of genes widened by rails on demand, summed over threads.
    static WIDENING_NANOS: AtomicU64 = AtomicU64::new(0);

    /// The CPU clock of the evaluating thread for the rails on demand, read only when the counters are on.
    pub fn widening_clock() -> Option<ThreadTime> {
        enabled().then(ThreadTime::now)
    }

    /// Adds the CPU time since `start` to the rails on demand.
    pub fn widening_lap(start: Option<ThreadTime>) {
        if let Some(start) = start {
            WIDENING_NANOS.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }

    /// The CPU clock of the evaluating thread, read only when the counters are on: off, a lap costs a branch.
    pub struct PhaseClock(Option<ThreadTime>);

    impl PhaseClock {
        pub fn start() -> PhaseClock {
            PhaseClock(enabled().then(ThreadTime::now))
        }
        /// Adds the CPU time since the last lap to the phase.
        pub fn lap(&mut self, phase: Phase) {
            if let Some(last) = self.0.as_mut() {
                let now = ThreadTime::now();
                let spent = now.as_duration().saturating_sub(last.as_duration());
                PHASE_NANOS[phase as usize].fetch_add(spent.as_nanos() as u64, Ordering::Relaxed);
                *last = now;
            }
        }
    }

    /// What the passes of `evaluate_once` did since the last take; the counters are reset to zero.
    #[derive(Debug, Clone, serde::Serialize)]
    pub struct PassStats {
        pub passes: usize,
        pub cut_off: usize,
        pub split_passes: usize,
        pub widenings: usize,
        pub band_reroutes: usize,
        pub band_lines: usize,
        pub line_rail_rounds: usize,
        pub block_lines: usize,
        pub chain_hits: usize,
        pub routed: usize,
        pub unrouted_first: usize,
        pub unrouted_last: usize,
        pub lane_checks: usize,
        pub lane_refusals: usize,
        /// CPU seconds of the evaluations widened by rails on demand, within the phases.
        pub widening_seconds: f64,
        /// CPU seconds by phase name.
        pub phase_seconds: BTreeMap<&'static str, f64>,
    }

    pub fn take_passes() -> PassStats {
        let take = |counter: &AtomicUsize| counter.swap(0, Ordering::Relaxed);
        PassStats {
            passes: take(&PASSES),
            cut_off: take(&CUT_OFF),
            split_passes: take(&SPLIT_PASSES),
            widenings: take(&WIDENINGS),
            band_reroutes: take(&BAND_REROUTES),
            band_lines: take(&BAND_LINES),
            line_rail_rounds: take(&LINE_RAIL_ROUNDS),
            block_lines: take(&BLOCK_LINES),
            chain_hits: take(&CHAIN_HITS),
            routed: take(&ROUTED),
            unrouted_first: take(&UNROUTED_FIRST),
            unrouted_last: take(&UNROUTED_LAST),
            lane_checks: take(&LANE_CHECKS),
            lane_refusals: take(&LANE_REFUSALS),
            widening_seconds: Duration::from_nanos(WIDENING_NANOS.swap(0, Ordering::Relaxed)).as_secs_f64(),
            phase_seconds: Phase::ALL
                .iter()
                .map(|&phase| {
                    let nanos = PHASE_NANOS[phase as usize].swap(0, Ordering::Relaxed);
                    (phase.name(), Duration::from_nanos(nanos).as_secs_f64())
                })
                .collect(),
        }
    }
}

pub fn evaluate<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
) -> Evaluation<'a> {
    evaluate_bounded(context, genes, parent, f64::INFINITY, None)
        .expect("without a bound the candidate is never cut off")
}

/// Evaluation with a bound: if the score without labels plus their smallest contribution is surely above the bound,
/// labels and the full score are skipped — None. A rounding reserve keeps the bound strict. The search's evaluation:
/// a child is widened on demand only while it could beat its parent.
pub fn evaluate_within<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
) -> Option<Evaluation<'a>> {
    // A summary read from a layout file carries routes and no score.
    let parent_score = parent.filter(|parent| !parent.score.parts.is_empty()).map(|parent| parent.score.total);
    evaluate_bounded(context, genes, parent, limit, parent_score)
}

/// Evaluation with a bound and rails on demand: a relation no route holds, a band drawn as a line or a label with no
/// place of its own widens by a rail the corridors of its relation, and the genes so widened are evaluated anew,
/// routed afresh: first the row and the column corridors together, then, when that is cheaper, each axis alone. The
/// cheapest layout stays. A candidate is widened only while it could win back what it lost: its score without those
/// terms is under the bound and under `beat`.
fn evaluate_bounded<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
    beat: Option<f64>,
) -> Option<Evaluation<'a>> {
    let mut best = evaluate_split(context, genes, parent, limit);
    // The rails the routing took for a relation that found no room are kept by every widening that follows.
    let mut base: Option<Genes> = match &best {
        Ok(evaluation)
            if evaluation.extra_column_rails != genes.extra_column_rails
                || evaluation.extra_row_rails != genes.extra_row_rails =>
        {
            Some(with_rails(genes, evaluation))
        }
        _ => None,
    };
    // With rails in the routing a relation that stays unrouted has had them: rails on demand are for labels.
    let rails_in_routing = context.settings.routing.line_rails_rounds > 0;
    // Every round adds a rail, and a corridor takes at most `search.max_extra_rails`: the rounds end.
    let rounds = context.settings.routing.rails_on_demand_rounds;
    for round in 0.. {
        if rounds > 0 && round >= rounds {
            break;
        }
        let from = base.as_ref().unwrap_or(genes);
        let ((rows, columns), without_losses) = match &best {
            Err(_) if rails_in_routing => break,
            Err(cut) => (corridors_between_ends(context.graph, from, &cut.failed), cut.without_losses),
            Ok(evaluation) => (lost_corridors(context, from, evaluation), without_losses(&evaluation.score)),
        };
        if !(without_losses < limit && beat.is_none_or(|score| without_losses < score)) {
            break;
        }
        let mut widenings = widen_corridors(from, &rows, &columns, context.settings.search.max_extra_rails);
        let Some(widest) = widenings.pop() else {
            break;
        };
        let better = |attempt: &Result<Evaluation, CutOff>, best: &Result<Evaluation, CutOff>| match (attempt, best) {
            (Ok(attempt), Ok(best)) => attempt.score.total < best.score.total - CHEAPER_BY,
            (Ok(_), Err(_)) => true,
            (Err(_), _) => false,
        };
        // `routing.relay_rails_on_demand`: a widening lays the relations on their hub paths of the evaluation it
        // widens, only those that lost their label routed anew; otherwise everything is routed afresh.
        let relay = match &best {
            Ok(evaluation) if context.settings.routing.relay_rails_on_demand => Some(relay_of(context, evaluation)),
            _ => None,
        };
        let relayed = |widened: &Genes| match &relay {
            Some((lost, _, fan_hub_sides, split)) => {
                let mut genes = widened.clone();
                genes.changed_edges.clone_from(lost);
                genes.moved_ports.clear();
                genes.shift = (0, 0);
                genes.fan_hub_sides.clone_from(fan_hub_sides);
                genes.split_at_source.clone_from(split);
                genes
            }
            None => widened.clone(),
        };
        let relay_parent = relay.as_ref().map(|(_, parent, _, _)| parent);
        stats::add(&stats::WIDENINGS, 1);
        let clock = stats::widening_clock();
        let attempt = evaluate_split(context, &relayed(&widest), relay_parent, limit);
        stats::widening_lap(clock);
        if !better(&attempt, &best) {
            // Still cut off with lost relations: the next round widens on from these rails.
            if attempt.is_err() && best.is_err() {
                base = Some(widest);
                continue;
            }
            break;
        }
        best = attempt;
        for next in widenings {
            stats::add(&stats::WIDENINGS, 1);
            let clock = stats::widening_clock();
            let attempt = evaluate_split(context, &relayed(&next), relay_parent, limit);
            stats::widening_lap(clock);
            if better(&attempt, &best) {
                best = attempt;
            }
        }
        // The next round widens on from the rails of the evaluation kept, those its routing took included.
        base = best.as_ref().ok().map(|evaluation| with_rails(genes, evaluation));
    }
    // The evaluation keeps the rails it was routed on.
    best.ok()
}

/// What a widening of rails on demand lays the relations by (`routing.relay_rails_on_demand`): the relations that lost
/// their label, routed anew; the routing of the evaluation as a parent, the others laid on its hub paths; the shapes of
/// its fan trees and its relations split at the source.
fn relay_of(context: &EvaluationContext, evaluation: &Evaluation) -> (Vec<usize>, EvaluationSummary, BTreeMap<usize, u8>, Vec<usize>) {
    let lost = lost_relations(evaluation, &context.settings.routing);
    let router = &evaluation.router;
    let parent = EvaluationSummary {
        width_rails: router.slots.width,
        height_rails: router.slots.height,
        column_starts: router.slots.column_starts.clone(),
        row_starts: router.slots.row_starts.clone(),
        routes: router.routes.clone(),
        hub_paths: evaluation.hub_paths.clone(),
        score: Score::default(),
        split_at_source: evaluation.split_at_source.clone(),
        fan_hub_sides: evaluation.fan_hub_sides.clone(),
        extra_column_rails: evaluation.extra_column_rails.clone(),
        extra_row_rails: evaluation.extra_row_rails.clone(),
        routing: None,
    };
    (lost, parent, evaluation.fan_hub_sides.clone(), evaluation.split_at_source.clone())
}


/// A widening is kept only when cheaper by more than the rounding of the score.
const CHEAPER_BY: f64 = 1e-9;

/// A candidate cut off by the bound: the relations its routing left without a way, and its bound without their price.
struct CutOff {
    failed: Vec<usize>,
    without_losses: f64,
    /// A relation found no room (`routing.line_rails_rounds`): the corridors that take a rail, and the routing so far
    /// as a parent whose hub paths the next routing lays the relations on.
    relay: Option<Relay>,
}

/// The routing of an evaluation that left a relation without room: the row and the column corridors to widen, and
/// the routes and hub paths laid so far.
struct Relay {
    rows: BTreeSet<usize>,
    columns: BTreeSet<usize>,
    /// The rails each of those corridors takes: as many as the widest relation stuck needs — a band its rail and its
    /// reach on either side, a line one.
    rails: i32,
    parent: EvaluationSummary,
}

/// The score without the terms of what a layout lost: unrouted relations, bands drawn as lines, labels with no place
/// of their own.
fn without_losses(score: &Score) -> f64 {
    let lost = ["unrouted", "bandNarrow", "labelMissing", "labelRelaxed"];
    score.total - score.parts.iter().filter(|(part, _)| lost.contains(part)).map(|(_, value)| value).sum::<f64>()
}

/// The relations that lost their way, their width or the place of their label: the unrouted ones, the bands no
/// corridor held whole, drawn as lines, and those of a label with no place of its own — missing, or relaxed beside
/// lines of other relations.
fn lost_relations(evaluation: &Evaluation, routing: &crate::settings::RoutingSettings) -> Vec<usize> {
    let labels = &evaluation.labels;
    let lost_labels = labels.missing.iter().chain(labels.relaxed.iter().map(|relaxed| &relaxed.label));
    // A band routed as a line in one pass asks for no rails: a corridor is no limit to it, a port or another band is.
    let narrow = evaluation.router.narrow_bands.iter().filter(|_| !routing.bands_in_one_pass);
    // An unrouted relation had its rails in the routing (`line_rails_rounds`): no rail helps it.
    let failed = evaluation.failed_edges.iter().filter(|_| routing.line_rails_rounds == 0);
    let mut lost: Vec<usize> = failed
        .chain(narrow)
        .copied()
        .chain(lost_labels.flat_map(|label| label.edges.iter().copied()))
        .collect();
    lost.sort_unstable();
    lost.dedup();
    lost
}

/// The row and the column corridors between the ends of the relations: the row corridors between their rows — the
/// rows a tall node covers counted —, the column corridors between their columns.
fn corridors_between_ends(graph: &DiagramGraph, genes: &Genes, relations: &[usize]) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let mut rows: BTreeSet<usize> = BTreeSet::new();
    let mut columns: BTreeSet<usize> = BTreeSet::new();
    for &edge in relations {
        let (source, target) = (graph.edges[edge].source, graph.edges[edge].target);
        let last_row = |node: usize| genes.row[node] + graph.span_of(node) - 1;
        let (upper, lower) = if genes.row[source] <= genes.row[target] { (source, target) } else { (target, source) };
        rows.extend((last_row(upper) + 1..=genes.row[lower]).map(|row| row as usize));
        let (left, right) = (genes.column[source].min(genes.column[target]), genes.column[source].max(genes.column[target]));
        columns.extend((left + 1..=right).map(|column| column as usize));
    }
    (rows, columns)
}

/// The corridors of the relations an evaluation lost (`lost_relations`): those between their ends, and those a piece
/// of their routes runs along — a vertical piece in a column corridor, a horizontal one in a row corridor.
fn lost_corridors(context: &EvaluationContext, genes: &Genes, evaluation: &Evaluation) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let lost = lost_relations(evaluation, &context.settings.routing);
    let (mut rows, mut columns) = corridors_between_ends(context.graph, genes, &lost);
    let slots = &evaluation.router.slots;
    // The corridor before the first line that ends after the coordinate; none inside a line.
    let corridor = |starts: &[i32], size: i32, at: i32| {
        let index = starts.iter().take_while(|&&start| start + size <= at).count();
        (index == starts.len() || at < starts[index]).then_some(index)
    };
    for route in lost.iter().filter_map(|&edge| evaluation.router.routes[edge].as_ref()) {
        for piece in route.points.windows(2) {
            let ((x0, y0), (x1, y1)) = (piece[0], piece[1]);
            if x0 == x1 && y0 != y1 {
                columns.extend(corridor(&slots.column_starts, context.sizes.node_width, x0));
            } else if y0 == y1 && x0 != x1 {
                rows.extend(corridor(&slots.row_starts, context.sizes.node_height, y0));
            }
        }
    }
    (rows, columns)
}

/// The genes with one more rail in the row corridors, in the column corridors and in both, the widest last. A
/// corridor that holds `max_rails` added rails already takes none; a widening that adds nothing, or repeats another,
/// is left out.
fn widen_corridors(genes: &Genes, rows: &BTreeSet<usize>, columns: &BTreeSet<usize>, max_rails: i32) -> Vec<Genes> {
    let none = BTreeSet::new();
    let mut widenings: Vec<Genes> = Vec::new();
    for (rows, columns) in [(rows, &none), (&none, columns), (rows, columns)] {
        let mut child = genes.clone();
        let mut added = false;
        for (corridors, rails) in [(rows, &mut child.extra_row_rails), (columns, &mut child.extra_column_rails)] {
            for &corridor in corridors {
                if rails.len() <= corridor {
                    rails.resize(corridor + 1, 0);
                }
                if rails[corridor] < max_rails {
                    rails[corridor] += 1;
                    added = true;
                }
            }
        }
        let repeated = widenings.iter().any(|other| {
            other.extra_row_rails == child.extra_row_rails && other.extra_column_rails == child.extra_column_rails
        });
        if added && !repeated {
            widenings.push(child);
        }
    }
    widenings
}

/// Evaluation with further routings that give labelled relations a piece of their own at the source. A label without
/// a place, or with a relaxed one, on a relation that shares its exit with other labelled relations: all of them are
/// routed anew with the split at the source, where each keeps a piece of its own, and the cheaper layout stays. The
/// pass repeats on the layout kept until its labels ask for no relation more, so a child with the set of its parent
/// as its gene repeats the parent's score — or as many times as `routing.split_rounds` allows.
fn evaluate_split<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
) -> Result<Evaluation<'a>, CutOff> {
    // The set is a gene: a child has it from its parent, a layout file from the layout it was found with.
    let mut best = evaluate_lined(context, genes, parent, limit, &genes.split_at_source)?;
    // The set only grows: the pass ends.
    let rounds = context.settings.routing.split_rounds;
    let mut round = 0;
    loop {
        let split = wider_split(context, &best);
        if split == best.split_at_source || (rounds > 0 && round == rounds) {
            return Ok(best);
        }
        stats::add(&stats::SPLIT_PASSES, 1);
        // The next routing starts from the rails the kept one took.
        let routed = with_rails(genes, &best);
        match evaluate_lined(context, &routed, None, f64::INFINITY, &split) {
            Ok(next) if next.score.total < best.score.total => best = next,
            _ => return Ok(best),
        }
        round += 1;
    }
}

/// The set of relations split at the source of an evaluation, with the labelled relations sharing an exit with a
/// relation whose label found no place or a relaxed one.
fn wider_split(context: &EvaluationContext, evaluation: &Evaluation) -> Vec<usize> {
    let edges = &context.graph.edges;
    let mut split: Vec<usize> = evaluation.split_at_source.clone();
    let labels = &evaluation.labels;
    let lost_labels = labels.missing.iter().chain(labels.relaxed.iter().map(|relaxed| &relaxed.label));
    for missing in lost_labels.filter(|missing| missing.edges.len() == 1) {
        let lost = missing.edges[0];
        let siblings: Vec<usize> = (0..edges.len())
            .filter(|&other| edges[other].source == edges[lost].source && edges[other].has_label())
            .collect();
        // Lines of other looks share their exit as a multiport, drawn side by side: as good as lines of other groups.
        let keys = &context.graph.line_keys;
        let other_look = |other: usize| {
            !keys.is_empty()
                && !crate::looks::LineKey::compatible(&keys[other], &keys[lost], true)
        };
        if siblings.iter().any(|&other| edges[other].group != edges[lost].group || other_look(other)) {
            split.extend(siblings);
        }
    }
    split.sort_unstable();
    split.dedup();
    split
}

/// The genes with the added rails an evaluation was routed on.
fn with_rails(genes: &Genes, evaluation: &Evaluation) -> Genes {
    let mut routed = genes.clone();
    routed.extra_column_rails.clone_from(&evaluation.extra_column_rails);
    routed.extra_row_rails.clone_from(&evaluation.extra_row_rails);
    routed
}

/// One routed evaluation in which no relation is short of a corridor (`routing.line_rails_rounds`): a relation that
/// finds no room adds a rail to each corridor where it got stuck, and the routing goes on — the relations laid already
/// kept on their hub paths, re-laid on rails, the stuck ones routed anew —, up to that many times. The evaluation
/// keeps the rails it was routed on.
fn evaluate_lined<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
    split_at_source: &[usize],
) -> Result<Evaluation<'a>, CutOff> {
    let rounds = context.settings.routing.line_rails_rounds;
    stats::add(&stats::ROUTED, 1);
    let mut current: Option<(Genes, EvaluationSummary)> = None;
    for round in 0..=rounds {
        let (genes_now, parent_now) = match &current {
            Some((widened, relay)) => (widened, Some(relay)),
            None => (genes, parent),
        };
        match evaluate_once(context, genes_now, parent_now, limit, split_at_source, round < rounds) {
            Err(CutOff { relay: Some(Relay { rows, columns, rails, parent: relay }), failed, .. }) => {
                if round == 0 {
                    stats::add(&stats::UNROUTED_FIRST, 1);
                }
                let mut next = genes_now.clone();
                if !add_rails(&mut next, &rows, &columns, rails, context.settings.search.max_extra_rails) {
                    // No corridor can take a rail more: the relation stays unrouted.
                    let last = evaluate_once(context, genes_now, parent_now, limit, split_at_source, false);
                    stats::add(&stats::UNROUTED_LAST, usize::from(last.as_ref().map_or_else(|cut| !cut.failed.is_empty(), |evaluation| !evaluation.failed_edges.is_empty())));
                    return last;
                }
                stats::add(&stats::LINE_RAIL_ROUNDS, 1);
                // The stuck relations are routed anew; every other one is laid on its hub path of this routing.
                next.changed_edges = failed;
                next.moved_ports.clear();
                next.shift = (0, 0);
                next.fan_hub_sides.clone_from(&relay.fan_hub_sides);
                current = Some((next, relay));
            }
            other => {
                let unrouted = other.as_ref().map_or_else(|cut| !cut.failed.is_empty(), |evaluation| !evaluation.failed_edges.is_empty());
                stats::add(&stats::UNROUTED_LAST, usize::from(unrouted));
                if round == 0 {
                    stats::add(&stats::UNROUTED_FIRST, usize::from(unrouted));
                }
                return other;
            }
        }
    }
    unreachable!("the last round asks for no rail")
}

/// `count` rails more in each of the row and the column corridors, up to `max_rails` added rails in one. Whether any
/// rail was added.
fn add_rails(genes: &mut Genes, rows: &BTreeSet<usize>, columns: &BTreeSet<usize>, count: i32, max_rails: i32) -> bool {
    let mut added = false;
    for (corridors, rails) in [(rows, &mut genes.extra_row_rails), (columns, &mut genes.extra_column_rails)] {
        for &corridor in corridors {
            if rails.len() <= corridor {
                rails.resize(corridor + 1, 0);
            }
            if rails[corridor] < max_rails {
                rails[corridor] = (rails[corridor] + count).min(max_rails);
                added = true;
            }
        }
    }
    added
}

/// The row and the column corridors of the hub steps where a relation got stuck: the corridor a step runs along, or,
/// for a step inside a column or a row, the corridors at its two ends that it crosses.
fn stuck_corridors(hubs: &HubGraph, steps: impl Iterator<Item = (usize, usize)>) -> (BTreeSet<usize>, BTreeSet<usize>) {
    use crate::slots::{Axis, STEP_X, STEP_Y, side_axis};
    let (mut rows, mut columns) = (BTreeSet::new(), BTreeSet::new());
    for (hub, direction) in steps {
        let (i, j) = hubs.position(hub);
        let (along, at, next, corridors, across) = if side_axis(direction) == Axis::Down {
            (i, j, j as i32 + STEP_Y[direction], &mut columns, &mut rows)
        } else {
            (j, i, i as i32 + STEP_X[direction], &mut rows, &mut columns)
        };
        if along % 2 == 0 {
            corridors.insert(along / 2);
        } else {
            across.extend([at as i32, next].into_iter().filter(|band| *band >= 0 && band % 2 == 0).map(|band| band as usize / 2));
        }
    }
    (rows, columns)
}

/// One evaluation with a given set of relations that split at their source. With `line_rails` a relation that finds
/// no room ends the routing at once with the corridors to widen and the routing so far (`CutOff::relay`).
fn evaluate_once<'a>(
    context: &'a EvaluationContext,
    genes: &Genes,
    parent: Option<&EvaluationSummary>,
    limit: f64,
    split_at_source: &[usize],
    line_rails: bool,
) -> Result<Evaluation<'a>, CutOff> {
    let graph = context.graph;
    let sizes = context.sizes;
    let settings = context.settings;
    stats::add(&stats::PASSES, 1);
    let mut clock = stats::PhaseClock::start();
    // Fan blocks: geometry and spine room in corridors before the slot layout is built.
    let fan_plan = plan_fan_blocks(graph, genes, sizes, settings);
    // The trunks of strict fans: the slot layout adds the frames that end before their corridor.
    let trunk_rails = crate::flows::strict_trunk_needs(graph, genes, sizes.port_straight, &context.router_parameters.branch_rooms);
    let label_needs = label_corridor_needs(graph, genes, sizes, settings, &fan_plan.blocks);
    let needs = CorridorNeeds {
        fan_rails: &fan_plan.corridor_rails,
        label_column_rails: &label_needs,
        trunk_rails: &trunk_rails,
        empty_band_rails: settings.grid.empty_band_pixels / sizes.rail_pixels,
        ports: PortPlaces::of(&settings.routing),
    };
    let slots = build_slot_layout(graph, genes, &needs, sizes);
    let mut router = Router::new(graph, slots, &context.router_parameters);
    router.widen_corridors = line_rails;
    router.split_at_source = split_at_source.iter().copied().collect();
    router.trunk_offsets = trunk_offsets(graph, genes);
    let bundle_mates = if settings.score.costs.prices_out() {
        crate::bundles::mates(graph, &genes.row, &genes.column, settings.score.bundle_fan_ends)
    } else {
        Vec::new()
    };
    router.bundle_mates = bundle_mates.clone();
    let bundle_groups = crate::hubs::bundle_groups(graph, &router.slots);
    router.bundle_groups = bundle_groups.clone();
    let strict_sides = crate::flows::strict_sides(graph, genes);
    router.strict_sides = strict_sides.clone();
    let mut random = Random::new(genes.routing_seed);
    let trees = tree_fans(graph, genes, &fan_plan.blocks);
    let mut units = Vec::new();
    let mut seen_fans = HashSet::default();
    // The relations of a tree in the routing order: the farthest end first.
    let mut tree_order: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for edge in routing_order(graph, genes, &mut random, settings.search.gene_free_routing) {
        match graph.edges[edge].fan {
            Some(fan) if fan_plan.blocks.contains_key(&fan) => {
                if seen_fans.insert(fan) {
                    units.push(RoutingUnit::FanBlock(fan));
                }
            }
            Some(fan) if trees.contains(&fan) => {
                if seen_fans.insert(fan) {
                    units.push(RoutingUnit::FanTree(fan));
                }
                tree_order.entry(fan).or_default().push(edge);
            }
            _ => units.push(RoutingUnit::Edge(edge)),
        }
    }
    // Bands in one pass: the bands before every line. Those of fan blocks first — a block is rigid, its member ports
    // and its spine fixed by the slots —, then the others by the slots between their ends, the shortest first: a short
    // band has no way round, a long one has; the routing order of the genes within each.
    let one_pass = settings.routing.bands_in_one_pass && !graph.band_rails.is_empty();
    if one_pass {
        let is_band = |edge: usize| graph.band(edge).is_some();
        let span = |edge: usize| {
            let data = &graph.edges[edge];
            graph.rows_apart(&genes.row, data.source, data.target).unsigned_abs() as usize
                + genes.column[data.source].abs_diff(genes.column[data.target]) as usize
        };
        let rank = |unit: &RoutingUnit| match unit {
            RoutingUnit::FanBlock(fan) if graph.fans[*fan].edges.iter().any(|&edge| is_band(edge)) => (0, 0),
            RoutingUnit::FanTree(fan) if graph.fans[*fan].edges.iter().any(|&edge| is_band(edge)) => {
                (1, graph.fans[*fan].edges.iter().map(|&edge| span(edge)).min().unwrap_or(0))
            }
            RoutingUnit::Edge(edge) if is_band(*edge) => (1, span(*edge)),
            _ => (2, 0),
        };
        units.sort_by_key(rank);
    }
    // A pair routed one before the other: the unit of the first moves to just before the unit of the second.
    for &(first, then) in &genes.routed_before {
        let holds = |unit: &RoutingUnit, edge: usize| match unit {
            RoutingUnit::Edge(own) => *own == edge,
            RoutingUnit::FanBlock(fan) | RoutingUnit::FanTree(fan) => graph.edges[edge].fan == Some(*fan),
        };
        let at = |edge: usize| units.iter().position(|unit| holds(unit, edge));
        if let (Some(from), Some(to)) = (at(first), at(then))
            && from > to
        {
            let unit = units.remove(from);
            units.insert(to, unit);
        }
    }
    // Fans laid out whole: their relations are routed together, never one of them alone.
    let whole: BTreeSet<usize> = fan_plan.blocks.keys().copied().chain(trees.iter().copied()).collect();
    // The parent's hub paths are taken for untouched relations, rail placement is done anew.
    let same_layout = parent.is_some_and(|parent| {
        router.slots.same_lines_as(
            parent.width_rails,
            parent.height_rails,
            &parent.column_starts,
            &parent.row_starts,
        )
    });
    let changed = with_block_neighbours(graph, &whole, genes.changed_edges.iter().copied().collect());
    if parent.is_some() {
        stats::add(&stats::CHILDREN, 1);
        stats::add(&stats::SAME_LAYOUT, same_layout as usize);
        stats::add(&stats::CHANGED, changed.len());
    }
    // On another slot layout the parent's paths move with the slots: a removed column or row shifts hubs by two bands.
    let shifted = !same_layout;
    let inherited_paths = parent
        .filter(|_| same_layout || shifted)
        .map(|parent| &parent.hub_paths);
    let parent_hub_width = parent.map_or(0, |parent| parent.column_starts.len() * 2 + 1);
    clock.lap(stats::Phase::Slots);
    let hubs = HubGraph::build(
        &router.slots,
        sizes.node_width,
        sizes.node_height,
        sizes.min_run,
        (0..graph.real_nodes)
            .map(|node| (genes.column[node] as usize, genes.row[node] as usize, sizes.span_of(node) as usize)),
    );
    let mut usage = HubUsage::new(&hubs);
    clock.lap(stats::Phase::Hubs);
    let tries = settings.routing.hub_paths;
    let frame_factor = settings.routing.hub_frame_factor;
    let single = SingleRouting {
        graph,
        genes,
        settings,
        hubs: &hubs,
        inherited_paths,
        changed: &changed,
        shifted,
        parent_hub_width,
        has_parent: parent.is_some(),
        tries,
        frame_factor,
    };
    // A band no corridor holds whole is never left unrouted. With `routing.bands_in_one_pass` it is routed as a line in
    // the same pass, below. Without it, everything is routed again from the start with such bands first and no
    // relation on its parent's path, so the lines routed before them no longer close their corridor. A band that still
    // finds none: everything is routed again in the first order with such bands routed as lines, and the score charges
    // each `band_narrow`, so the search widens its corridor.
    let mut narrow: HashSet<usize> = HashSet::default();
    let mut first_lost: Option<HashSet<usize>> = None;
    let fresh = SingleRouting { inherited_paths: None, ..single };
    let (failed_edges, hub_paths, fan_hub_sides) = loop {
        let mut failed_edges = Vec::new();
        let mut hub_paths: Vec<Option<HubPath>> = vec![None; graph.edges.len()];
        let mut fan_hub_sides = genes.fan_hub_sides.clone();
        let bands_first = narrow.is_empty() && first_lost.is_some();
        let single = if bands_first { &fresh } else { &single };
        let order: Vec<&RoutingUnit> = match first_lost.as_ref().filter(|_| bands_first) {
            Some(lost) => {
                let holds_band = |unit: &&RoutingUnit| match unit {
                    RoutingUnit::FanBlock(fan) | RoutingUnit::FanTree(fan) => {
                        graph.fans[*fan].edges.iter().any(|edge| lost.contains(edge))
                    }
                    RoutingUnit::Edge(edge) => lost.contains(edge),
                };
                units.iter().filter(holds_band).chain(units.iter().filter(|unit| !holds_band(unit))).collect()
            }
            None => units.iter().collect(),
        };
        for unit in order {
            match unit {
                RoutingUnit::FanBlock(fan) => {
                    let block = fan_plan.blocks[fan];
                    let trunk_path = RefCell::new(None);
                    let find = |router: &Router, goal: &TrunkGoal| {
                        let (path, trunk) = trunk_by_hubs(router, &hubs, &usage, goal, tries, frame_factor)?;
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
                    if !routed && settings.routing.line_rails_rounds > 0 {
                        // A block that finds no routing as a block — a port of a member taken, no trunk, a branch
                        // that meets another route — has its relations routed one by one, as a tree with no shape
                        // does: the score charges the fan the signs it breaks, not a relation unrouted.
                        stats::add(&stats::BLOCK_LINES, 1);
                        for &edge in &graph.fans[*fan].edges {
                            let path = single.route(&mut router, &mut usage, edge);
                            if path.is_none() {
                                failed_edges.push(edge);
                            }
                            hub_paths[edge] = path;
                        }
                    } else if !routed {
                        failed_edges.extend(graph.fans[*fan].edges.iter().copied());
                    } else if let Some(path) = trunk_path.into_inner() {
                        usage.occupy(&path, graph.trunk_group(graph.fans[*fan].edges[0]));
                    }
                }
                RoutingUnit::FanTree(fan) => {
                    let order = &tree_order[fan];
                    match route_fan_tree(&mut router, &mut usage, &single, *fan, order) {
                        Some((shape, paths)) => {
                            if shape == NO_SHAPE {
                                fan_hub_sides.remove(fan);
                            } else {
                                fan_hub_sides.insert(*fan, shape);
                            }
                            for (edge, path) in paths {
                                hub_paths[edge] = Some(path);
                            }
                        }
                        // No shape of the tree fits: its relations go one by one, as without the tree.
                        None => {
                            fan_hub_sides.remove(fan);
                            for &edge in order {
                                let path = single.route(&mut router, &mut usage, edge);
                                if path.is_none() {
                                    failed_edges.push(edge);
                                }
                                hub_paths[edge] = path;
                            }
                        }
                    }
                }
                RoutingUnit::Edge(edge) => {
                    let path = single.route(&mut router, &mut usage, *edge);
                    if path.is_none() {
                        failed_edges.push(*edge);
                    }
                    hub_paths[*edge] = path;
                }
            }
        }
        let lost: HashSet<usize> = failed_edges.iter().copied().filter(|&edge| graph.band(edge).is_some()).collect();
        // Bands in one pass: a band that found no way is routed as a line now, after the others, and the pass ends —
        // but one that got stuck on rails, while the routing may still take rails (`line_rails`), stays lost: its
        // corridors take a rail as a line's do.
        if one_pass && !lost.is_empty() && settings.score.costs.band_narrow > 0.0 {
            let stuck = router.stuck.borrow().iter().map(|&(edge, _, _)| edge).collect::<HashSet<usize>>();
            let mut lost: Vec<usize> = lost.into_iter().filter(|edge| !(line_rails && stuck.contains(edge))).collect();
            lost.sort_unstable();
            failed_edges.retain(|edge| !lost.contains(edge));
            stats::add(&stats::BAND_LINES, lost.len());
            for edge in lost {
                router.narrow_bands.insert(edge);
                let path = single.route(&mut router, &mut usage, edge);
                if path.is_none() {
                    failed_edges.push(edge);
                }
                hub_paths[edge] = path;
            }
            break (failed_edges, hub_paths, fan_hub_sides);
        }
        // Bands first is kept only when every relation found its way: else the first order with narrow bands.
        let kept = lost.is_empty() && (!bands_first || failed_edges.is_empty());
        if settings.score.costs.band_narrow <= 0.0 || kept || !narrow.is_empty() {
            break (failed_edges, hub_paths, fan_hub_sides);
        }
        if !bands_first {
            first_lost = Some(lost);
        } else {
            narrow = first_lost.take().unwrap_or(lost);
        }
        stats::add(&stats::BAND_REROUTES, 1);
        router = Router::new(graph, router.slots.clone(), &context.router_parameters);
        router.widen_corridors = line_rails;
        router.split_at_source = split_at_source.iter().copied().collect();
    router.trunk_offsets = trunk_offsets(graph, genes);
        router.bundle_mates = bundle_mates.clone();
        router.bundle_groups = bundle_groups.clone();
        router.strict_sides = strict_sides.clone();
        router.narrow_bands = narrow.clone();
        usage = HubUsage::new(&hubs);
    };
    clock.lap(stats::Phase::Routing);
    // A relation found no room: the corridors where it got stuck take a rail, and the next routing lays the others on
    // the hub paths of this one (`evaluate_lined`).
    if line_rails && !failed_edges.is_empty() {
        let stuck = router.stuck.borrow();
        let steps = stuck.iter().filter(|(edge, _, _)| failed_edges.contains(edge)).map(|&(_, hub, direction)| (hub, direction));
        let (mut rows, mut columns) = stuck_corridors(&hubs, steps);
        let rails = failed_edges.iter().map(|&edge| graph.band(edge).map_or(1, |band| 2 * band.reach + 1)).max().unwrap_or(1);
        let unplaced: Vec<usize> =
            failed_edges.iter().copied().filter(|edge| !stuck.iter().any(|(stuck_edge, _, _)| stuck_edge == edge)).collect();
        let (between_rows, between_columns) = corridors_between_ends(graph, genes, &unplaced);
        rows.extend(between_rows);
        columns.extend(between_columns);
        drop(stuck);
        let parent = EvaluationSummary {
            width_rails: router.slots.width,
            height_rails: router.slots.height,
            column_starts: router.slots.column_starts.clone(),
            row_starts: router.slots.row_starts.clone(),
            routes: router.routes.clone(),
            hub_paths,
            score: Score::default(),
            split_at_source: split_at_source.to_vec(),
            fan_hub_sides,
            extra_column_rails: genes.extra_column_rails.clone(),
            extra_row_rails: genes.extra_row_rails.clone(),
            routing: None,
        };
        return Err(CutOff { failed: failed_edges, without_losses: f64::INFINITY, relay: Some(Relay { rows, columns, rails, parent }) });
    }
    realign_forks(&mut router, graph, &fan_plan.blocks);
    if settings.routing.port_plan {
        let missing = labels_missing(graph, sizes, settings, &genes.split_fans);
        crate::port_plan::plan_ports(&mut router, !settings.routing.search_port_plan, &|router| realign_forks(router, graph, &fan_plan.blocks), &missing);
    }
    let routing_score = score_routing(genes, &router, &settings.score);
    clock.lap(stats::Phase::Score);
    let margin = 1e-6 * (1.0 + limit.abs());
    if routing_score.bound() + context.label_floor > limit + margin {
        let costs = &settings.score.costs;
        let lost = failed_edges.len() as f64 * costs.unrouted + router.narrow_bands.len() as f64 * costs.band_narrow;
        stats::add(&stats::CUT_OFF, 1);
        return Err(CutOff { failed: failed_edges, without_losses: routing_score.bound() + context.label_floor - lost, relay: None });
    }
    let labels = place_labels(graph, &router, sizes, &settings.labels, off_trunk_bias(settings), &genes.split_fans);
    let score = finish_score(routing_score, graph, &labels, &settings.score);
    clock.lap(stats::Phase::Labels);
    Ok(Evaluation {
        router,
        hub_paths,
        labels,
        score,
        failed_edges,
        split_at_source: split_at_source.to_vec(),
        fan_hub_sides,
        extra_column_rails: genes.extra_column_rails.clone(),
        extra_row_rails: genes.extra_row_rails.clone(),
    })
}

/// Relations routed anew, widened around the fan blocks and fan trees a move touched. A whole fan never inherits: it
/// is routed anew, after the single relations standing before it in the routing order, and those would keep the
/// parent's paths laid when the fan stood elsewhere or had another shape — into the port its trunk now needs at the
/// shared node, or into a target port facing the spine. So once one relation of a whole fan is routed anew, every
/// relation of its shared node and of its targets is routed anew with it.
fn with_block_neighbours(graph: &DiagramGraph, whole: &BTreeSet<usize>, mut changed: HashSet<usize>) -> HashSet<usize> {
    if changed.is_empty() {
        return changed;
    }
    for &fan in whole {
        let fan_data = &graph.fans[fan];
        if !fan_data.edges.iter().any(|edge| changed.contains(edge)) {
            continue;
        }
        changed.extend(graph.edges_touching(&fan_data.nodes()));
    }
    changed
}

/// Forks on neighbouring rails: a relation routed earlier did not know a later one's turn. A relation going
/// straight moves its turn onto the fork rail; failing that, the neighbour moves its turn onto this one's rail.
/// Relations of fan blocks are left alone: their forks are set by the spine. A fan tree's lines are aligned like any:
/// its shape is measured before, and a fork moved onto one point only shares more.
fn realign_forks(router: &mut Router, graph: &DiagramGraph, fan_blocks: &BTreeMap<usize, FanBlockGeometry>) {
    let in_block = |edge: usize| graph.edges[edge].fan.is_some_and(|fan| fan_blocks.contains_key(&fan));
    let mut tried = HashSet::default();
    loop {
        let Some(split) = router.offset_forks().into_iter().find(|split| {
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

/// The members of the fan trees with a trunk offset (`Genes::trunk_offsets`), with it and whether the fan goes into its
/// shared node.
fn trunk_offsets(graph: &DiagramGraph, genes: &Genes) -> crate::hashing::HashMap<usize, (i32, bool)> {
    let mut offsets = crate::hashing::HashMap::default();
    for (&fan, &rails) in &genes.trunk_offsets {
        let into_hub = graph.fans[fan].direction != crate::graph::FanDirection::Outgoing;
        for &edge in &graph.fans[fan].edges {
            offsets.insert(edge, (rails, into_hub));
        }
    }
    offsets
}

/// Routing order by the genes' strategy. Relations of one fan go together, from the farthest target to the nearest.
/// `gene_free` (`search.gene_free_routing`): main first whatever the genes say, with no noise — equal keys keep the
/// order of the spec, the sort being stable.
pub fn routing_order(graph: &DiagramGraph, genes: &Genes, random: &mut Random, gene_free: bool) -> Vec<usize> {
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
        .map(|_| if gene_free { 0.0 } else { random.next_fraction() * 0.5 })
        .collect();
    let strategy = if gene_free { RoutingOrder::PrimaryFirst } else { genes.routing_order };
    let key = |edge: usize| -> f64 {
        let data = &graph.edges[edge];
        let in_fan = data.fan.is_some();
        match strategy {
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
    let mut seen_fans = HashSet::default();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings with a step along the tree's own lines at half the price, the rest built in.
    fn tree_settings() -> Settings {
        let mut settings = Settings::for_tests();
        settings.routing.fan_tree_step = 0.5;
        settings
    }

    /// The spec on the given slots, evaluated with no parent; the genes edited first.
    fn evaluated<R>(
        json: &str,
        slots: &[(i32, i32)],
        settings: &Settings,
        edit: impl Fn(&mut Genes),
        read: impl FnOnce(&DiagramGraph, &Genes, &EvaluationContext, &Evaluation) -> R,
    ) -> R {
        let spec = crate::spec::tests::spec_from_json(json);
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = slots.iter().map(|slot| slot.0).collect();
        genes.column = slots.iter().map(|slot| slot.1).collect();
        graph.restore_covered(&mut genes);
        genes.split_fans.clear();
        genes.loose_fans.clear();
        edit(&mut genes);
        let context = EvaluationContext::new(&graph, &sizes, settings);
        let evaluation = evaluate(&context, &genes, None);
        read(&graph, &genes, &context, &evaluation)
    }

    /// Rails of the routes, a rail several of them share counted once, and the sum over the routes.
    fn rails(evaluation: &Evaluation, edges: &[usize]) -> (usize, usize) {
        let mut once = HashSet::default();
        let mut sum = 0;
        for &edge in edges {
            let route = evaluation.router.routes[edge].as_ref().expect("routed");
            for pair in route.crossings.windows(2) {
                once.insert((pair[0].min(pair[1]), pair[0].max(pair[1])));
            }
            sum += route.length;
        }
        (once.len(), sum)
    }

    /// Three relations into one node from ends in different frames: a loose fan.
    const THREE_IN: &str = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "containers":[{"id":"box","label":"Box","contains":["a"]}],
        "fans":[{"id":"in"}],
        "relations":[{"from":"a","to":"hub","fan":"in"},{"from":"b","to":"hub","fan":"in"},{"from":"c","to":"hub","fan":"in"}]}"#;

    const TWO_IN: &str = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"}],
        "containers":[{"id":"box","label":"Box","contains":["a"]}],
        "fans":[{"id":"in"}],
        "relations":[{"from":"a","to":"hub","fan":"in"},{"from":"b","to":"hub","fan":"in"}]}"#;
    const FOUR_IN: &str = r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
        "containers":[{"id":"box","label":"Box","contains":["a"]}],
        "fans":[{"id":"in"}],
        "relations":[{"from":"a","to":"hub","fan":"in"},{"from":"b","to":"hub","fan":"in"},{"from":"c","to":"hub","fan":"in"},{"from":"d","to":"hub","fan":"in"}]}"#;

    const ACROSS: &str = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
        "containers":[{"id":"box","label":"Box","contains":["c","d"]}],
        "relations":[{"from":"a","to":"b"}]}"#;

    /// The target ports of the relations, in relation order.
    fn entries(evaluation: &Evaluation, edges: &[usize]) -> Vec<(usize, usize, i32)> {
        edges.iter().map(|&edge| evaluation.router.routes[edge].as_ref().expect("routed").target_port_key).collect()
    }

    /// Three ends above, beside and below the level of the hub, left of it: the tree enters by one port and shares
    /// its trunk.
    #[test]
    fn a_fan_of_three_loose_ends_routes_as_one_trunk() {
        let slots = [(2, 3), (0, 0), (2, 0), (4, 0)];
        let edges = [0, 1, 2];
        evaluated(THREE_IN, &slots, &tree_settings(), |_| {}, |_, _, _, evaluation| {
            let on_entries = entries(evaluation, &edges);
            assert!(on_entries.iter().all(|&entry| entry == on_entries[0]), "one port: {on_entries:?}");
            let (once, sum) = rails(evaluation, &edges);
            assert!(once < sum, "one trunk: {once} of {sum}");
            assert!(evaluation.fan_hub_sides.contains_key(&0));
        });
    }

    /// A fan of two tries the lines one by one and the trunk: ends on one side of the hub share a trunk, ends on
    /// opposite sides keep their own lines.
    #[test]
    fn a_fan_of_two_tries_separate_lines_and_a_trunk() {
        let edges = [0, 1];
        let entered = |slots: &[(i32, i32)]| evaluated(TWO_IN, slots, &tree_settings(), |_| {}, |_, _, _, evaluation| entries(evaluation, &edges));
        let trunk = entered(&[(2, 3), (0, 0), (2, 0)]);
        assert_eq!(trunk[0], trunk[1], "a trunk");
        let apart = entered(&[(2, 2), (2, 0), (2, 4)]);
        assert_ne!(apart[0], apart[1], "two lines");
    }

    /// Two ends left of the hub and two right: the tree takes two trunks, one into each side, rather than forcing one
    /// trunk around the node.
    #[test]
    fn ends_on_two_sides_of_the_hub_take_two_trunks() {
        let slots = [(2, 2), (1, 0), (3, 0), (1, 4), (3, 4)];
        let edges = [0, 1, 2, 3];
        evaluated(FOUR_IN, &slots, &tree_settings(), |_| {}, |_, _, _, evaluation| {
            let entries = entries(evaluation, &edges);
            assert_eq!(entries[0], entries[1], "{entries:?}");
            assert_eq!(entries[2], entries[3], "{entries:?}");
            assert_ne!(entries[0], entries[2], "{entries:?}");
            let (once, sum) = rails(evaluation, &edges);
            assert!(once < sum);
        });
    }

    /// A tree redrawn from its layout — the hub side in the genes, the hub paths in the routing record — and a tree
    /// routed anew from the gene alone keep the routes and the score.
    #[test]
    fn a_tree_redrawn_keeps_its_routes() {
        let slots = [(2, 2), (1, 0), (3, 0), (1, 4), (3, 4)];
        let settings = tree_settings();
        evaluated(FOUR_IN, &slots, &settings, |_| {}, |graph, genes, context, evaluation| {
            let points = |evaluation: &Evaluation| -> Vec<Vec<(i32, i32)>> {
                evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed").points.clone()).collect()
            };
            let mut kept = genes.child();
            kept.fan_hub_sides.clone_from(&evaluation.fan_hub_sides);
            assert!(!kept.fan_hub_sides.is_empty());
            let record = evaluate(context, genes, None).summary().routing_record(graph);
            let saved = EvaluationSummary::from_routing_record(graph, &record);
            let redrawn = evaluate(context, &kept, Some(&saved));
            assert_eq!(points(&redrawn), points(evaluation));
            assert_eq!(redrawn.score.total, evaluation.score.total);
            assert_eq!(redrawn.fan_hub_sides, evaluation.fan_hub_sides);
            let anew = evaluate(context, &kept, None);
            assert_eq!(points(&anew), points(evaluation));
            assert_eq!(anew.score.total, evaluation.score.total);
        });
    }

    /// Two nodes either side of a frame that holds neither: the straight path crosses the frame twice. Priced in the
    /// hub path, the frame is gone around and the score is lower; at factor 0 the path runs straight, as before.
    #[test]
    fn a_hub_path_goes_around_a_frame_it_need_not_cross() {
        let slots = [(1, 0), (1, 4), (0, 2), (2, 2)];
        let route = |factor: f64| {
            let mut settings = Settings::for_tests();
            settings.routing.hub_frame_factor = factor;
            evaluated(ACROSS, &slots, &settings, |_| {}, |_, _, _, evaluation| {
                let score = &evaluation.score;
                let frames = score.part(crate::score::Term::FrameCrossing);
                (evaluation.router.routes[0].as_ref().expect("routed").bends, frames, score.total)
            })
        };
        let (straight_bends, straight_frames, straight_total) = route(0.0);
        assert_eq!(straight_bends, 0);
        assert!(straight_frames > 0.0);
        let (around_bends, around_frames, around_total) = route(1.0);
        assert!(around_bends > 0);
        assert_eq!(around_frames, 0.0);
        assert!(around_total < straight_total);
    }

    /// Settings with `ports` ports a side and `extra` the price of an extra port in use.
    fn port_settings(ports: usize, extra: f64) -> Settings {
        let mut settings = Settings::for_tests();
        settings.routing.ports_per_side = ports;
        settings.score.costs.extra_port = extra;
        settings.search.more_ports = ports > 1;
        settings
    }

    /// The same, the ports as the routing lays them: no port plan.
    fn routed_port_settings(ports: usize, extra: f64) -> Settings {
        let mut settings = port_settings(ports, extra);
        settings.routing.port_plan = false;
        settings
    }

    /// A price of an extra port small beside a bend.
    const EXTRA_PORT: f64 = 5.0;

    /// The bends of every route and whether it uses an extra port at either end.
    fn bends_and_extra(evaluation: &Evaluation) -> Vec<(usize, bool)> {
        let ports = &evaluation.router.slots.ports;
        evaluation
            .router
            .routes
            .iter()
            .map(|route| {
                let route = route.as_ref().expect("routed");
                (route.bends, ports[route.source_port].extra || ports[route.target_port].extra)
            })
            .collect()
    }

    const PAIR: &str = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}],
        "relations":[{"from":"a","to":"b"},{"from":"b","to":"a"}]}"#;

    /// Two opposite relations between neighbours: with one port a side the entry and the exit can not share the side,
    /// so one line goes around; with more ports they run as two parallel straight lines between facing ports.
    #[test]
    fn opposite_relations_between_neighbours_run_as_two_straight_lines() {
        let slots = [(0, 0), (0, 2)];
        // One port a side as the routing lays it: the port plan's side rule would straighten the line by a port of its
        // own.
        let one = evaluated(PAIR, &slots, &routed_port_settings(1, EXTRA_PORT), |_| {}, |_, _, _, evaluation| bends_and_extra(evaluation));
        assert!(one.iter().any(|&(bends, _)| bends > 0), "{one:?}");
        evaluated(PAIR, &slots, &port_settings(3, EXTRA_PORT), |_| {}, |_, _, _, evaluation| {
            assert_eq!(bends_and_extra(evaluation).iter().map(|&(bends, _)| bends).collect::<Vec<_>>(), [0, 0]);
            let routes: Vec<&Route> = evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed")).collect();
            assert_ne!(routes[0].source_port_key, routes[1].target_port_key, "an entry and an exit take two ports");
            // Facing ports: each line leaves and enters at one offset, on one level.
            assert!(routes.iter().all(|route| route.source_port_key.2 == route.target_port_key.2));
            let parts = &evaluation.score.parts;
            // One extra port opens at each of the two nodes.
            assert_eq!(parts.iter().find(|(part, _)| *part == "extraPort").map(|(_, value)| *value), Some(2.0 * EXTRA_PORT));
            assert!(!parts.iter().any(|(part, _)| *part == "mixedPort"));
        });
    }

    const TALL: &str = r#"{"nodes":[{"id":"tall","name":"Tall","children":[{"name":"One"},{"name":"Two"},{"name":"Three"},{"name":"Four"},{"name":"Five"},{"name":"Six"}]},
        {"id":"side","name":"Side"}],
        "relations":[{"from":"side","to":"tall"}]}"#;

    /// A neighbour level with a row of a tall node off its middle row: one port a side gives a step of two bends,
    /// the port of that row a straight line.
    #[test]
    fn a_row_port_of_a_tall_node_takes_a_straight_line() {
        let spec = crate::spec::tests::spec_from_json(TALL);
        let settings = Settings::for_tests();
        let span = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid).span_of(0);
        assert!(span >= 2, "the node is tall: {span}");
        // The middle covered row is the upper of two; the first row below it is off the middle.
        let row = (span - 1) / 2 + 1;
        let slots = [(0, 0), (row, 2)];
        let one = evaluated(TALL, &slots, &routed_port_settings(1, EXTRA_PORT), |_| {}, |_, _, _, evaluation| bends_and_extra(evaluation));
        assert!(one[0].0 > 0, "{one:?}");
        let more = evaluated(TALL, &slots, &routed_port_settings(3, EXTRA_PORT), |_| {}, |_, _, _, evaluation| bends_and_extra(evaluation));
        assert_eq!(more, [(0, true)]);
        // The port plan prices the one port in use on a side as the side's own (`port_plan::mark_extra_ports`).
        let planned = evaluated(TALL, &slots, &port_settings(3, EXTRA_PORT), |_| {}, |_, _, _, evaluation| bends_and_extra(evaluation));
        assert_eq!(planned, [(0, false)]);
    }

    const TWO_OUT: &str = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
        "relations":[{"from":"a","to":"b"},{"from":"a","to":"c"},{"from":"b","to":"c"}]}"#;

    /// Where one port a side serves every line without a bend, crossing or detour more, no extra port opens: the
    /// routes and the score are those of one port a side.
    #[test]
    fn no_extra_port_opens_when_nothing_is_gained() {
        let slots = [(0, 0), (0, 2), (2, 2)];
        let read = |settings: &Settings| {
            evaluated(TWO_OUT, &slots, settings, |_| {}, |_, _, _, evaluation| {
                let routes: Vec<Vec<usize>> =
                    evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed").crossings.clone()).collect();
                (routes, bends_and_extra(evaluation), evaluation.score.total)
            })
        };
        let (one_routes, _, one_total) = read(&port_settings(1, EXTRA_PORT));
        let (more_routes, more_ends, more_total) = read(&port_settings(3, EXTRA_PORT));
        assert!(more_ends.iter().all(|&(_, extra)| !extra), "{more_ends:?}");
        assert_eq!(more_routes, one_routes);
        assert_eq!(more_total, one_total);
    }

    const COLOURS: &str = r##"{"types":{"money":{"legend":"Money","color":"#16a34a"},
            "orders":{"legend":"Orders","color":"#dc2626"},
            "events":{"legend":"Events","color":"#2563eb","line":"dashed"}},
        "nodes":[{"id":"hub","name":"Hub"},{"id":"east","name":"East"},{"id":"south","name":"South"},{"id":"north","name":"North"}],
        "fans":[{"id":"out"}],
        "relations":[{"from":"hub","to":"north","type":"money","fan":"out"},{"from":"hub","to":"east","type":"orders","fan":"out"},
            {"from":"hub","to":"south","type":"events","fan":"out"}]}"##;

    /// A fan of three colours: its relations take three line groups and leave the hub by one port, a multiport,
    /// which the sign «one port» counts as one port.
    #[test]
    fn a_fan_of_three_colours_leaves_by_one_port_counted_once() {
        let spec = crate::spec::tests::spec_from_json(COLOURS);
        let mut settings = port_settings(3, EXTRA_PORT);
        settings.score.costs.signs.port.explicit = EXTRA_PORT;
        settings.render.node_types =
            crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        graph.separate_incompatible(&crate::looks::line_keys(&spec, &settings.render.node_types));
        let groups: HashSet<u32> = graph.edges.iter().map(|edge| edge.group).collect();
        assert_eq!(groups.len(), 3);
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![0, 0, 1, 2];
        genes.column = vec![0, 2, 2, 2];
        graph.restore_covered(&mut genes);
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        let ports: HashSet<usize> = evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed").source_port).collect();
        assert_eq!(ports.len(), 1, "one port: {ports:?}");
        assert!(!evaluation.score.parts.iter().any(|(part, _)| *part == "bundle"), "{}", evaluation.score.summary());
    }

    /// The graph of a spec with types as a drawing builds it at the default settings: strict fans joined, the looks
    /// of a fan in groups of their own, bands kept.
    fn typed_graph(json: &str) -> (crate::spec::DiagramSpec, Settings, RailSizes, DiagramGraph) {
        let spec = crate::spec::tests::spec_from_json(json);
        let mut settings = Settings::for_tests();
        settings.render.node_types =
            crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
            graph.join_strict_fans();
        graph.separate_incompatible(&crate::looks::line_keys(&spec, &settings.render.node_types));
        graph.band_rails = crate::looks::band_rails(&spec, &settings.render.node_types, settings.sizes.rail_pixels);
        (spec, settings, sizes, graph)
    }

    /// A fan of three looks with its ends in a column right of the hub, the middle one level with it: the lines keep
    /// the fan's trunk group, so the tree leaves the hub by one port — a multiport — and no line takes a side of its
    /// own.
    #[test]
    fn a_fan_of_three_looks_in_a_column_leaves_by_one_port() {
        let (_, settings, sizes, graph) = typed_graph(COLOURS);
        let trunks: HashSet<u32> = (0..graph.edges.len()).map(|edge| graph.trunk_group(edge)).collect();
        let groups: HashSet<u32> = graph.edges.iter().map(|edge| edge.group).collect();
        assert_eq!((trunks.len(), groups.len()), (1, 3));
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        // hub, east, south, north
        genes.row = vec![1, 1, 2, 0];
        genes.column = vec![0, 1, 1, 1];
        graph.restore_covered(&mut genes);
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        let ports: HashSet<usize> = evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed").source_port).collect();
        assert_eq!(ports.len(), 1, "one port: {ports:?}; {}", evaluation.score.summary());
    }

    /// A fan of several looks stands as a block, its lines sharing the block's port, trunk and spine as a multiport;
    /// one with a band among its looks does not, for a band needs a corridor of its own.
    #[test]
    fn a_fan_of_several_looks_is_a_block_unless_a_band_is_among_them() {
        let (_, _, _, graph) = typed_graph(COLOURS);
        assert!(graph.fans[0].blockable);
        let banded = COLOURS.replace(r##""events":{"legend":"Events","color":"#2563eb","line":"dashed"}"##, r##""events":{"legend":"Events","band":14}"##);
        let (_, _, _, graph) = typed_graph(&banded);
        assert!(!graph.fans[0].blockable);
    }

    /// An explicit fan of three looks whose ends are items of a strict column, the hub in a strict row with the first:
    /// the lines share the trunk the strict fan needs, so every relation is routed.
    #[test]
    fn a_fan_of_three_looks_along_a_strict_flow_routes_every_relation() {
        let (_, settings, sizes, graph) = typed_graph(
            r##"{"types":{"goods":{"legend":"Goods","color":"#16a34a"},"money":{"legend":"Money","color":"#dc2626"},
                    "papers":{"legend":"Papers","color":"#2563eb","line":"dashed"}},
                "nodes":[{"id":"office","name":"Office"},{"id":"store","name":"Store"},{"id":"bank","name":"Bank"},{"id":"registry","name":"Registry"}],
                "fans":[{"id":"out","label":"after docking"}],
                "relations":[{"from":"office","to":"store","type":"goods","fan":"out"},{"from":"office","to":"bank","type":"money","fan":"out"},
                    {"from":"office","to":"registry","type":"papers","fan":"out"}],
                "flows":[{"id":"col","kind":"column","items":["store","bank","registry"]},{"id":"row","kind":"row","items":["office","store"]}]}"##,
        );
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![0, 0, 1, 2];
        genes.column = vec![0, 1, 1, 1];
        graph.restore_covered(&mut genes);
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        assert!(evaluation.failed_edges.is_empty(), "{}", evaluation.score.summary());
    }

    /// A band no corridor holds whole: two neighbours closer than the band is wide. With `routing.line_rails_rounds`
    /// at 0 and `band_narrow` it is routed as a line and pays its price; at 0 it stays unrouted, as before the key.
    /// With rounds of rails the corridors take rails and it is routed as a band.
    #[test]
    fn a_band_no_corridor_holds_is_routed_as_a_line() {
        let json = r##"{"types":{"pipe":{"legend":"Pipe","band":60}},
            "nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
            "relations":[{"from":"a","to":"c","type":"pipe"},{"from":"a","to":"b"},{"from":"b","to":"c"}],
            "flows":[{"id":"line","kind":"row","items":["a","b","c"]}]}"##;
        let (_, mut settings, sizes, graph) = typed_graph(json);
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![0, 0, 0];
        genes.column = vec![0, 1, 2];
        graph.restore_covered(&mut genes);
        let narrow = settings.score.costs.band_narrow;
        assert!(narrow > 0.0);
        // The corridors as a limit to a relation: no rails in the routing.
        let rounds = settings.routing.line_rails_rounds;
        assert!(rounds > 0);
        settings.routing.line_rails_rounds = 0;
        for (price, routed) in [(narrow, true), (0.0, false)] {
            settings.score.costs.band_narrow = price;
            let context = EvaluationContext::new(&graph, &sizes, &settings);
            let evaluation = evaluate(&context, &genes, None);
            assert_eq!(evaluation.router.routes[0].is_some(), routed, "{}", evaluation.score.summary());
            let paid = evaluation.score.parts.iter().any(|(part, _)| *part == "bandNarrow");
            assert_eq!(paid, routed, "{}", evaluation.score.summary());
        }
        // A corridor is no limit (`routing.line_rails_rounds`): the band stuck on rails takes rails where it got stuck
        // and is routed as a band, not as a line, and the evaluation keeps the rails.
        settings.routing.line_rails_rounds = rounds;
        settings.score.costs.band_narrow = narrow;
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        assert!(evaluation.router.routes[0].is_some() && evaluation.router.narrow_bands.is_empty(), "{}", evaluation.score.summary());
        let added: i32 = evaluation.extra_row_rails.iter().chain(&evaluation.extra_column_rails).sum();
        assert!(added > 0, "{}", evaluation.score.summary());
    }

    /// Bands among lines: three rows of two nodes, bands and a line along them, bands and lines across between the
    /// rows.
    const BANDS: &str = r##"{"types":{"flow":{"legend":"Flow","band":14}},
        "nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"},{"id":"f","name":"F"}],
        "relations":[{"from":"a","to":"b","type":"flow"},{"from":"c","to":"d"},{"from":"e","to":"f","type":"flow"},
            {"from":"a","to":"d"},{"from":"c","to":"f","type":"flow"},{"from":"b","to":"e"}]}"##;

    /// A band from the top left runs down the corridor beside the node it enters and turns into it two rails off its
    /// side; a line from the node above that one, whose bottom faces a third node, comes down the same corridor.
    const HEAD_BESIDE_BAND: &str = r##"{"types":{"flow":{"legend":"Flow","band":8}},
        "nodes":[{"id":"desk","name":"Desk"},{"id":"gate","name":"Gate"},{"id":"segments","name":"Segments"},{"id":"settings","name":"Settings"},
            {"id":"core","name":"Core"},{"id":"store","name":"Store"}],
        "relations":[{"from":"desk","to":"gate","type":"flow","role":"main"},{"from":"gate","to":"core","type":"flow","role":"main"},
            {"from":"segments","to":"core"},{"from":"settings","to":"core"},{"from":"store","to":"settings"}]}"##;

    /// The last turns of bands into their ports that lines entering by the same port share, arriving the same way:
    /// (band, line, the band's last piece in rails).
    fn shared_last_turns(evaluation: &Evaluation, graph: &DiagramGraph) -> Vec<(usize, usize, i32)> {
        let routes: Vec<&crate::router::Route> = evaluation.router.routes.iter().flatten().collect();
        let direction = |a: (i32, i32), b: (i32, i32)| ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let mut pairs = Vec::new();
        for band in routes.iter().filter(|route| graph.band(route.edge).is_some()) {
            for line in routes.iter().filter(|route| graph.band(route.edge).is_none() && route.target_port == band.target_port) {
                let (b, l) = (&band.points, &line.points);
                let (nb, nl) = (b.len(), l.len());
                if nb >= 3 && nl >= 3 && b[nb - 2] == l[nl - 2] && direction(b[nb - 3], b[nb - 2]) == direction(l[nl - 3], l[nl - 2]) {
                    let last = (b[nb - 1].0 - b[nb - 2].0).abs() + (b[nb - 1].1 - b[nb - 2].1).abs();
                    pairs.push((band.edge, line.edge, last));
                }
            }
        }
        pairs
    }

    /// The line would run down the band's rail into the band's port and take its last turn, whose last piece of two
    /// rails leaves no room for the line's head beside the band's: it takes the last turn of no band whose last piece
    /// is that short, and here enters by another side.
    #[test]
    fn a_line_takes_no_last_turn_of_a_band_too_short_for_its_head() {
        let (spec, settings, sizes, mut graph) = typed_graph(HEAD_BESIDE_BAND);
        graph.head_extents = crate::looks::head_extents(&spec, &settings.render.node_types, settings.sizes.rail_pixels);
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        // desk, gate, segments, settings, core, store
        genes.row = vec![0, 0, 0, 1, 2, 1];
        genes.column = vec![0, 1, 2, 2, 2, 1];
        graph.restore_covered(&mut genes);
        let line = 2;
        let band = graph.band(1).expect("a band");
        let [along, across] = graph.head_extents[line][1];
        let needed = band.head_half + settings.render.multiport_gap / settings.sizes.rail_pixels + across + along;
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        assert!(evaluation.failed_edges.is_empty(), "{}", evaluation.score.summary());
        let short: Vec<_> = shared_last_turns(&evaluation, &graph).into_iter().filter(|&(_, _, last)| (last as f64) < needed).collect();
        assert!(short.is_empty(), "{short:?}");
    }

    /// A band keeps its reach: no piece of a line of another group runs along it nearer than the reach — a line that
    /// shares its port runs on its rail and stands beside it in the picture —, and its last piece holds its head.
    #[test]
    fn a_band_keeps_the_rails_beside_it_and_room_for_its_head() {
        let spec = crate::spec::tests::spec_from_json(BANDS);
        let mut settings = Settings::for_tests();
        settings.render.node_types = crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        graph.band_rails = crate::looks::band_rails(&spec, &settings.render.node_types, settings.sizes.rail_pixels);
        let band = graph.band(0).expect("a band");
        assert_eq!((band.reach, graph.band(1)), (1, None));
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![0, 0, 2, 2, 4, 4];
        genes.column = vec![0, 2, 0, 2, 0, 2];
        graph.restore_covered(&mut genes);
        let context = EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = evaluate(&context, &genes, None);
        let unrouted: Vec<usize> = (0..graph.edges.len()).filter(|&edge| evaluation.router.routes[edge].is_none()).collect();
        assert!(unrouted.is_empty(), "unrouted {unrouted:?}: {}", evaluation.score.summary());
        let routes: Vec<&crate::router::Route> = evaluation.router.routes.iter().map(|route| route.as_ref().expect("routed")).collect();
        let pieces = |route: &crate::router::Route| -> Vec<(bool, i32, i32, i32)> {
            route.points.windows(2).map(|pair| {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                match ay == by {
                    true => (true, ay, ax.min(bx), ax.max(bx)),
                    false => (false, ax, ay.min(by), ay.max(by)),
                }
            }).collect()
        };
        for (edge, route) in routes.iter().enumerate() {
            let Some(band) = graph.band(edge) else { continue };
            let last = route.points.len() - 2;
            let (a, b) = (route.points[last], route.points[last + 1]);
            assert!((a.0 - b.0).abs() + (a.1 - b.1).abs() >= band.head, "relation {edge}: {:?}", route.points);
            for other in routes.iter().filter(|other| other.group != route.group) {
                // A line that shares a port with the band runs on its rail, beside it in the picture.
                let shared = other.source_port == route.source_port || other.target_port == route.target_port;
                for (along, line, from, to) in pieces(route) {
                    for (other_along, other_line, other_from, other_to) in pieces(other) {
                        let overlap = from.max(other_from) < to.min(other_to);
                        let apart = (line - other_line).abs();
                        assert!(
                            along != other_along || !overlap || apart > band.reach || (shared && apart == 0),
                            "relation {} runs beside band {edge}: {:?} and {:?}",
                            other.edge,
                            route.points,
                            other.points
                        );
                    }
                }
            }
        }
    }

    /// A fan block from a node in a frame of two nesting levels up into two nodes of another frame: a spine laid its
    /// fixed offset off the targets, in a corridor that did not count the frames around the shared node, fell on the
    /// top border of the lower frame.
    const FAN_BETWEEN_FRAMES: &str = r#"{"nodes":[{"id":"arch","name":"Archive"},{"id":"agg","name":"Aggregates"},{"id":"worker","name":"Worker"},{"id":"base","name":"Base"}],
        "containers":[{"id":"store","label":"Store","contains":["arch","agg"]},{"id":"service","label":"Service","contains":["worker","file"]},
            {"id":"file","label":"File","contains":["base"]}],
        "fans":[{"id":"ddl","label":"create and migrate the schema","technology":"SQL"}],
        "relations":[{"from":"worker","to":"arch","fan":"ddl"},{"from":"worker","to":"agg","fan":"ddl"}]}"#;

    /// A fan block's corridor counts the frames around its shared node beyond the spine: the block between two
    /// frames is routed whole with no rail on demand, and its label has its place.
    #[test]
    fn a_fan_block_corridor_holds_the_frames_around_its_shared_node() {
        let slots = [(0, 1), (0, 2), (1, 1), (1, 0)];
        evaluated(FAN_BETWEEN_FRAMES, &slots, &Settings::for_tests(), |_| {}, |_, genes, _, evaluation| {
            assert!(evaluation.failed_edges.is_empty(), "{}", evaluation.score.summary());
            assert!(evaluation.labels.missing.is_empty(), "{}", evaluation.score.summary());
            assert_eq!(evaluation.extra_row_rails, genes.extra_row_rails, "no rail on demand");
        });
    }

    /// The corridors between the ends of a relation: the row corridors between their rows, below the last row a tall
    /// node covers, and the column corridors between their columns. Each widening adds one rail: the rows alone, the
    /// columns alone, both; one that repeats another or adds nothing is left out.
    #[test]
    fn the_corridors_between_the_ends_are_widened_by_rows_by_columns_and_both() {
        let json = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
            "relations":[{"from":"a","to":"b"},{"from":"c","to":"a"}]}"#;
        let spec = crate::spec::tests::spec_from_json(json);
        let settings = Settings::for_tests();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let graph = DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
        genes.row = vec![3, 0, 3];
        genes.column = vec![1, 3, 0];
        genes.extra_row_rails = vec![0, 2];
        genes.extra_column_rails = Vec::new();
        // a → b: rows 0 and 3, columns 1 and 3; c → a: one row, columns 0 and 1.
        let (rows, columns) = corridors_between_ends(&graph, &genes, &[0]);
        assert_eq!((rows.into_iter().collect::<Vec<_>>(), columns.into_iter().collect::<Vec<_>>()), (vec![1, 2, 3], vec![2, 3]));
        let (rows, columns) = corridors_between_ends(&graph, &genes, &[1]);
        assert!(rows.is_empty());
        assert_eq!(columns.into_iter().collect::<Vec<_>>(), vec![1]);
        let (rows, columns) = corridors_between_ends(&graph, &genes, &[0, 1]);
        let widenings = widen_corridors(&genes, &rows, &columns, 2);
        let rails: Vec<(Vec<i32>, Vec<i32>)> =
            widenings.iter().map(|genes| (genes.extra_row_rails.clone(), genes.extra_column_rails.clone())).collect();
        assert_eq!(
            rails,
            vec![
                (vec![0, 2, 1, 1], vec![]),
                (vec![0, 2], vec![0, 1, 1, 1]),
                (vec![0, 2, 1, 1], vec![0, 1, 1, 1]),
            ],
            "corridor 1 holds the most rails already"
        );
        // Columns only: the rows-only widening adds nothing, and both repeats the columns alone.
        let widenings = widen_corridors(&genes, &BTreeSet::new(), &columns, 2);
        assert_eq!(widenings.len(), 1);
        assert_eq!(widenings[0].extra_column_rails, vec![0, 1, 1, 1]);
        assert!(widen_corridors(&genes, &BTreeSet::from([1]), &BTreeSet::new(), 2).is_empty());
    }
}
