//! The laying of a placement: the one routing of a picture, whatever drew its slots — the search's winner, quick, a
//! redraw. The placement is routed afresh in the fixed order, then passes on its routes, each in rounds: swaps of
//! ports, band chains on one level, every shape of every fan tree, then the correction loop. In a round every child of
//! the pass is evaluated; the cheapest child below the layout's score becomes the layout and the next round starts from
//! it, and a round with no better child ends the pass. The slots never change here.

use crate::routing::evaluation::{EvaluationContext, EvaluationSummary, evaluate_within};
use crate::genes::Laying;
use crate::hashing::HashSet;
use crate::parallel::{map_in_parallel, thread_count};
use crate::random::Random;
use crate::score::ROUNDING;
use std::sync::Arc;

/// A layout on its way through the passes: its genes and the routes of its last evaluation.
struct Laid {
    genes: Laying,
    summary: Arc<EvaluationSummary>,
    /// The rails its genes held before its routing added rails on demand: those a correction chose, none of the
    /// placement's.
    own_rails: (Vec<i32>, Vec<i32>),
}

impl Laid {
    /// A child as the layout that takes its parent's place: the routing choices its evaluation made become its genes.
    fn promoted(mut genes: Laying, summary: EvaluationSummary) -> Laid {
        let own_rails = (genes.extra_column_rails.clone(), genes.extra_row_rails.clone());
        genes.changed_edges.clear();
        genes.split_at_source.clone_from(&summary.split_at_source);
        genes.fan_hub_sides.clone_from(&summary.fan_hub_sides);
        genes.extra_column_rails.clone_from(&summary.extra_column_rails);
        genes.extra_row_rails.clone_from(&summary.extra_row_rails);
        Laid { genes, summary: Arc::new(summary), own_rails }
    }
}

/// The one routing of a picture: its placement laid afresh — the routing of the placement in the fixed order, the
/// shapes of its fan trees, the correction loop —, whatever drew it: the search's winner, quick, a redraw. The routing
/// choices of the genes given are dropped (`Laying::placement_only`): the routes are a function of the placement. The
/// genes and the routes it ends with, for the picture.
pub fn lay(context: &EvaluationContext, genes: &Laying) -> (Laying, EvaluationSummary) {
    let threads = thread_count(context.settings.search.threads);
    let genes = genes.placement_only();
    let summary = evaluate_within(context, &genes, None, f64::INFINITY).expect("a layout without a bound is evaluated").summary();
    let start = Laid::promoted(genes, summary);
    // The passes: swaps of ports, band chains on one level, then the fork of the fan trees — every shape of every
    // tree, the cheapest kept —, then the correction loop.
    let start = swaps(context, start, threads);
    let start = chain_ports(context, start, threads);
    let start = tree_shapes(context, start, threads);
    let layout = corrected(context, start, threads);
    let summary = Arc::unwrap_or_clone(layout.summary);
    (layout.genes, summary)
}

/// The score a laying chooses by: the score less `routing.straight_band_bonus` for every band whose route runs
/// straight: a straight band is the plain answer where one fits. Without the bonus, the score.
fn choice(context: &EvaluationContext, summary: &EvaluationSummary) -> f64 {
    let bonus = context.settings.routing.straight_band_bonus;
    if bonus <= 0.0 {
        return summary.score.total;
    }
    let straight = summary.routes.iter().flatten().filter(|route| route.points.len() == 2 && context.graph.band(route.edge).is_some()).count();
    summary.score.total - bonus * straight as f64
}

/// Rounds of children on a layout: every child of a round is evaluated, bounded by the layout's score; the cheapest
/// child below it becomes the layout — the first of equal ones — and the next round starts from it. A round without a
/// child, or without a better one, ends the rounds.
fn rounds(
    context: &EvaluationContext,
    mut laid: Laid,
    rounds: usize,
    mut children_of: impl FnMut(&Laying, &EvaluationSummary) -> Vec<Laying>,
    threads: usize,
) -> Laid {
    for _ in 0..rounds {
        let children = children_of(&laid.genes, &laid.summary);
        if children.is_empty() {
            break;
        }
        // With the straight-band bonus a child may score more and still be chosen: its bound is the layout's
        // choice plus the bonus of every band.
        let score = choice(context, &laid.summary);
        let bands = context.graph.edges.iter().enumerate().filter(|&(edge, _)| context.graph.band(edge).is_some()).count();
        let bound = score + context.settings.routing.straight_band_bonus.max(0.0) * bands as f64;
        let children: Vec<Laying> = children
            .into_iter()
            .map(|mut genes| {
                genes.normalize();
                genes
            })
            .collect();
        let parent = &laid.summary;
        let summaries = map_in_parallel(&children, threads, |genes| {
            evaluate_within(context, genes, Some(parent), bound).map(|evaluation| evaluation.summary())
        });
        // The better children, cheapest first; the sort is stable, so the first of equal ones leads.
        let mut better: Vec<(Laying, EvaluationSummary)> = children
            .into_iter()
            .zip(summaries)
            .filter_map(|(genes, summary)| Some((genes, summary?)))
            .filter(|(_, summary)| choice(context, summary) < score - ROUNDING)
            .collect();
        better.sort_by(|first, second| choice(context, &first.1).total_cmp(&choice(context, &second.1)));
        // Rails added on demand belong to the routing that needed them: a child that leaves the rails as its parent
        // laid them is laid afresh with its parent's own rails alone, its routing adding the rails it needs — so a
        // layout, which keeps no rails, lays again as it was laid —, and stays only where that laying is still the
        // better one; else the next better child. A child that sets rails of its own keeps them.
        let rails = (&laid.genes.extra_column_rails, &laid.genes.extra_row_rails);
        let own = &laid.own_rails;
        let fresh = better.into_iter().find_map(|(mut genes, summary)| {
            if (&genes.extra_column_rails, &genes.extra_row_rails) != rails || (rails.0 == &own.0 && rails.1 == &own.1) {
                return Some((genes, summary));
            }
            (genes.extra_column_rails, genes.extra_row_rails) = own.clone();
            let summary = evaluate_within(context, &genes, None, bound)?.summary();
            (choice(context, &summary) < score - ROUNDING).then_some((genes, summary))
        });
        let Some((genes, summary)) = fresh else {
            break;
        };
        laid = Laid::promoted(genes, summary);
    }
    laid
}

/// `search.final_tree_shapes`: rounds on the layout in which every other shape of every fan tree gives a child — the
/// search lays a tree in one shape (`search.one_tree_shape`), the laying tries them all. The cheapest child below the
/// layout's score becomes the layout and the next round starts from it.
fn tree_shapes(
    context: &EvaluationContext,
    layout: Laid,
    threads: usize,
) -> Laid {
    let count = context.settings.search.final_tree_shapes;
    if count == 0 {
        return layout;
    }
    let graph = context.graph;
    let children = |genes: &Laying, _: &EvaluationSummary| crate::routing::reroutes::tree_shape_children(graph, genes);
    rounds(context, layout, count, children, threads)
}

/// The children of one round of the correction loop: every correction of every defect
/// the loop answers (`corrections::correction_defects`), each routing anew the relations it names with the other routes
/// kept. A move of sides or of ports gives every variant for every relation of the defect, and a widening every
/// corridor beside its nodes: no target is drawn. Children of one operation are made once.
fn correction_children(
    graph: &crate::graph::DiagramGraph,
    genes: &Laying,
    summary: &EvaluationSummary,
    random: &mut Random,
    settings: &crate::settings::SearchSettings,
) -> Vec<Laying> {
    use crate::routing::reroutes::{Correction, Reroute, apply_correction};
    // Every variant of a move: the loop draws no target and no variant.
    let every = usize::MAX;
    let mut children = Vec::new();
    for defect in crate::routing::corrections::correction_defects(graph, genes, &summary.score, settings) {
        for correction in crate::routing::corrections::correction_moves(graph, genes, defect, settings) {
            let mut reroute = |restriction| crate::routing::reroutes::reroute(graph, genes, summary, restriction, random, settings, every);
            match correction {
                Correction::RerouteSides | Correction::RerouteSidesAny => {
                    for &edge in &defect.edges {
                        children.extend(reroute(Reroute::Sides(edge)));
                    }
                }
                Correction::RerouteOtherPort if settings.more_ports => {
                    for &edge in &defect.edges {
                        children.extend(reroute(Reroute::OtherPort(edge)));
                    }
                }
                Correction::RerouteAddRails => children.extend(reroute(Reroute::AddRails(&defect.nodes))),
                _ => children.extend(apply_correction(graph, genes, summary, defect, correction, random, settings)),
            }
        }
    }
    let mut seen = HashSet::default();
    // A fan never falls apart: no correction forbids a member a port or a side at the fan's shared node.
    children.retain(|child| !parts_a_fan(graph, genes, child) && seen.insert(child.operation.clone()));
    children
}

/// Whether a child forbids a relation a port or a side, that its parent left open, at the shared node of its fan or of
/// an implicit bundle it may belong to (`hubs::may_bundle`): the member would leave the trunk.
fn parts_a_fan(graph: &crate::graph::DiagramGraph, parent: &Laying, child: &Laying) -> bool {
    let fan_end = |edge: usize| graph.edges[edge].fan.map(|fan| graph.fans[fan].direction == crate::graph::FanDirection::Outgoing);
    // The ends a trunk holds: (at the source, at the target).
    let held = |edge: usize| match fan_end(edge) {
        Some(outgoing) => (outgoing, !outgoing),
        None => (crate::routing::hubs::may_bundle(graph, edge, true), crate::routing::hubs::may_bundle(graph, edge, false)),
    };
    let (none, no_sides): (Vec<i32>, Vec<usize>) = (Vec::new(), Vec::new());
    let ports = child.avoided_ports.iter().any(|(&edge, ports)| {
        let (source, target) = held(edge);
        let before = parent.avoided_ports.get(&edge);
        (source && ports.source != *before.map_or(&none, |before| &before.source))
            || (target && ports.target != *before.map_or(&none, |before| &before.target))
    });
    let sides = child.avoided_sides.iter().any(|(&edge, sides)| {
        let (source, target) = held(edge);
        let before = parent.avoided_sides.get(&edge);
        (source && sides.outgoing != *before.map_or(&no_sides, |before| &before.outgoing))
            || (target && sides.incoming != *before.map_or(&no_sides, |before| &before.incoming))
    });
    ports || sides
}

/// The correction loop: rounds on a layout in which every correction of every defect the search would consider gives
/// children (`correction_children`); the cheapest child below the layout's score becomes the layout and the next round
/// starts from it, up to `search.correction_depth` rounds; a round with no better child ends the loop. At 0 the layout
/// comes back as it is.
fn corrected(
    context: &EvaluationContext,
    layout: Laid,
    threads: usize,
) -> Laid {
    let settings = &context.settings.search;
    if settings.correction_depth == 0 {
        return layout;
    }
    let graph = context.graph;
    let mut random = Random::new(settings.random_seed);
    let children = |genes: &Laying, summary: &EvaluationSummary| correction_children(graph, genes, summary, &mut random, settings);
    rounds(context, layout, settings.correction_depth, children, threads)
}

/// `search.final_swap_ports`: rounds of `reroute swap-ports` on the layout. Every two lines of one side that run
/// together and meet on the grid give a child; the cheapest child below the layout's score becomes the layout, and the
/// next round starts from it. A round without a better child ends the pass.
fn swaps(
    context: &EvaluationContext,
    layout: Laid,
    threads: usize,
) -> Laid {
    let settings = &context.settings.search;
    if settings.final_swap_ports == 0 || !settings.more_ports {
        return layout;
    }
    let graph = context.graph;
    let mut random = Random::new(settings.random_seed);
    let children = |genes: &Laying, summary: &EvaluationSummary| {
        crate::routing::reroutes::swaps_of_crossing_sides(graph, genes, summary, &mut random, settings.max_variants_per_operator)
    };
    rounds(context, layout, settings.final_swap_ports, children, threads)
}

/// `search.final_chain_ports`: rounds of `reroute chain-ports` on the layout. Every band chain off one level at a node
/// gives two children — the band out taking the port level with the band in, or the other way round
/// (`chain_level_children`); the cheapest child below the layout's score becomes the layout. A layout without such a
/// chain gives no child and costs nothing.
fn chain_ports(
    context: &EvaluationContext,
    layout: Laid,
    threads: usize,
) -> Laid {
    let settings = &context.settings.search;
    if settings.final_chain_ports == 0 || !settings.more_ports || context.graph.band_chains.is_empty() {
        return layout;
    }
    let graph = context.graph;
    // A chain through several nodes also takes one common level in one step.
    let children = |genes: &Laying, summary: &EvaluationSummary| {
        let limit = settings.max_variants_per_operator;
        let mut children = crate::routing::reroutes::chain_level_children(graph, genes, summary, limit);
        children.extend(crate::routing::reroutes::chain_whole_children(graph, genes, summary, limit));
        children
    };
    rounds(context, layout, settings.final_chain_ports, children, threads)
}
