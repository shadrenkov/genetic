//! Genetic search without crossover, with selection by lineages.
//!
//! A lineage is one composition: an initial layout and its descendants. A lineage keeps several best members.
//! A generation is about children_per_generation children: each lineage gets its share, parents are its members,
//! children are mutations driven by the parent's defects. Evaluation runs in parallel (workers.rs).
//!
//! Lineage death: after a grace period a lineage dies if over a window of generations its best score improved by less than
//! min_improvement_share and it is not among the leaders. A twin lineage (its best member has the composition of a better
//! lineage's best member) dies too; with twins_lose_members, during twin_grace_generations it only loses those members.
//! Shares of dead lineages go to survivors; search breadth comes from the initial seeding.
//!
//! Stop: CPU time of all threads, a fallback wall-clock limit or an evaluation count — whichever comes first;
//! early — on stagnation. CPU time is fairer than wall-clock: on a loaded machine a wall-clock search runs
//! longer but does the same work. With the same seed and evaluation limit the result is identical on any machine
//! and with any thread count, unless time runs out first.
//!
//! A previous layout carried onto the spec (previous.rs) is evaluated together with the initial ones and
//! always gets its own lineage: from then on it competes with the rest on equal terms.

use crate::evaluation::{EvaluationContext, EvaluationSummary};
use crate::genes::Genes;
use crate::mutations::{
    Mutation, apply_mutation, compact_all_sides, mutations_for_defect, swap_containers,
};
use crate::settings::{RandomCall, StagnationOf};
use crate::placement::initial_placement;
use crate::random::Random;
use crate::score::{Defect, DefectKind};
use crate::workers::{EvaluationTask, evaluate_in_parallel, thread_count};
use cpu_time::ProcessTime;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

/// Evaluated candidate.
#[derive(Clone)]
pub struct Candidate {
    pub genes: Genes,
    pub summary: Arc<EvaluationSummary>,
    pub score: f64,
    pub composition: String,
    pub lineage: usize,
    pub depth: usize,
}

struct Lineage {
    id: usize,
    members: Vec<Candidate>,
    best: f64,
    history: Vec<f64>,
    born_generation: usize,
    /// Composition of the initial layout; only for the lineage log.
    origin: String,
    /// With `twins_lose_members`: the best candidates of compositions other than the best member's that did not fit
    /// among the members. They take over when the twin rule removes members.
    reserve: Vec<Candidate>,
}

/// Tally of one move kind: how many were tried, how many beat the parent, how many gave a new best score.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct OperationStats {
    pub tried: usize,
    pub better_than_parent: usize,
    pub new_best: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct GenerationRecord {
    pub generation: usize,
    pub evaluations: usize,
    pub milliseconds: u128,
    pub lineages: usize,
    pub children: usize,
    pub killed: usize,
    pub best: f64,
    pub median: f64,
    pub worst: f64,
    pub best_parts: Vec<(String, f64)>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ImprovementRecord {
    pub generation: usize,
    pub evaluations: usize,
    pub milliseconds: u128,
    pub score: f64,
    pub operation: String,
    pub cause: String,
    pub lineage: usize,
    pub depth: usize,
    pub parts: Vec<(String, f64)>,
    #[serde(skip)]
    pub genes: Genes,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LineageRecord {
    pub id: usize,
    pub born_generation: usize,
    pub died_generation: Option<usize>,
    pub death_cause: Option<String>,
    pub origin: String,
    /// Best lineage score by generation.
    pub history: Vec<(usize, f64)>,
}

/// Search progress for the report.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SearchTrace {
    pub generations: Vec<GenerationRecord>,
    pub improvements: Vec<ImprovementRecord>,
    pub operations: BTreeMap<String, OperationStats>,
    /// The same tally by the reason of the move: a defect kind, chain, the leaders' probe, random move.
    #[serde(default)]
    pub causes: BTreeMap<String, OperationStats>,
    /// The same tally by the defect row and the move of it the search picked, `kind (case)|move|main or fallback`:
    /// in the search and in chains alike.
    #[serde(default)]
    pub picks: BTreeMap<String, OperationStats>,
    pub lineages: BTreeMap<usize, LineageRecord>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchStats {
    pub evaluations: usize,
    pub generations: usize,
    pub milliseconds: u128,
    pub cpu_milliseconds: u128,
    pub threads: usize,
    pub stopped_because: Option<String>,
}

pub struct SearchOutcome {
    pub best: Candidate,
    pub trace: SearchTrace,
    pub stats: SearchStats,
}

fn parts_owned(summary: &EvaluationSummary) -> Vec<(String, f64)> {
    summary
        .score
        .parts
        .iter()
        .map(|(name, value)| (name.to_string(), *value))
        .collect()
}

fn operation_kind(operation: &str) -> String {
    let mut words = operation.split(' ');
    let kind = words.next().unwrap_or("init");
    // A unified move names its mode with the second word: the statistics keep the modes apart.
    match (kind, words.next()) {
        ("reroute" | "place_fan", Some(mode)) => format!("{kind} {mode}"),
        // `move_unit <goal> <unit kind>`.
        ("move_unit", Some(goal)) => format!("{kind} {goal} {}", words.next().unwrap_or("")),
        ("compact", Some(scope)) if crate::mutations::COMPACT_SCOPES.contains(&scope) => format!("{kind} {scope}"),
        _ => kind.to_string(),
    }
}

/// Compactions already given to the search: a layout and a compaction of it. `compact` has no random choice, so the
/// same parent would get the same children again.
type Compacted = HashSet<(u64, String)>;

/// What a compaction depends on: cells, added rails, split fans, flow kinds.
fn layout_key(genes: &Genes) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&genes.row, &genes.column, &genes.extra_row_rails, &genes.extra_column_rails, &genes.split_fans).hash(&mut hasher);
    format!("{:?}", genes.flow_kinds).hash(&mut hasher);
    hasher.finish()
}

/// Leaves the compactions the search has not yet tried on this layout and remembers them. Other moves pass.
fn fresh_compactions(parent: &Genes, children: Vec<Genes>, compacted: &mut Compacted) -> Vec<Genes> {
    let key = layout_key(parent);
    children
        .into_iter()
        .filter(|child| !child.operation.starts_with("compact ") || compacted.insert((key, child.operation.clone())))
        .collect()
}

/// Children of a move for a defect. A compaction the layout has already had gives way to another move of the row.
fn defect_children(
    graph: &crate::graph::DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    defect: &Defect,
    random: &mut Random,
    settings: &crate::settings::SearchSettings,
    compacted: &mut Compacted,
) -> Vec<Genes> {
    let moves = crate::defects::move_chances(graph, genes, defect, settings);
    let picked = crate::defects::pick_move(&moves, random);
    let mut mutation = moves[picked].0;
    let mut children = apply_mutation(graph, genes, parent, defect, mutation, random, settings);
    let compaction = matches!(mutation, Mutation::Compact | Mutation::CompactOuter);
    if compaction {
        children = fresh_compactions(genes, children, compacted);
    }
    // A compaction the layout has had, or a main move with no children, gives way to another move of the row.
    if children.is_empty() {
        let others: Vec<Mutation> = moves
            .iter()
            .enumerate()
            .filter(|(index, (other, _, _))| {
                if compaction { !matches!(other, Mutation::Compact | Mutation::CompactOuter) } else { *index != picked }
            })
            .map(|(_, (other, _, _))| *other)
            .collect();
        if !others.is_empty() {
            mutation = *random.pick(&others);
            children = apply_mutation(graph, genes, parent, defect, mutation, random, settings);
        }
    }
    if crate::evaluation::stats::enabled() {
        let row = crate::defects::row_of(graph, genes, defect);
        let name = format!("{mutation:?}");
        let main = moves.iter().any(|(other, main, _)| *main && format!("{other:?}") == name);
        let picked = format!(
            "{}|{mutation:?}|{}",
            row.name(),
            if main { "main" } else { "fallback" }
        );
        for child in &mut children {
            child.picked = picked.clone();
        }
    }
    children
}

/// Distinct candidates: one composition with one rounded score and one set of flow kinds is one candidate. A child
/// that only changed a flow kind is not its parent's duplicate.
fn distinct(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|candidate| {
            seen.insert(format!(
                "{}|{}|{:?}",
                candidate.composition,
                candidate.score.round(),
                candidate.genes.flow_kinds
            ))
        })
        .collect()
}

/// The best candidate of every composition. The previous layout always stays.
fn distinct_compositions(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|candidate| {
            let fresh = seen.insert(candidate.composition.clone());
            fresh || candidate.genes.operation == PREVIOUS_OPERATION
        })
        .collect()
}

/// A lineage keeps the best distinct candidates of the pool as members. With `twins_lose_members` the best of the
/// rest whose composition differs from the best member's go to the reserve.
fn keep_members(lineage: &mut Lineage, mut pool: Vec<Candidate>, settings: &crate::settings::SearchSettings) {
    pool.sort_by(by_score);
    let mut pool = distinct(pool).into_iter();
    lineage.members = pool.by_ref().take(settings.members_per_lineage).collect();
    lineage.best = lineage.members[0].score;
    if settings.twins_lose_members {
        let leader = lineage.members[0].composition.clone();
        let mut rest: Vec<Candidate> = pool
            .chain(std::mem::take(&mut lineage.reserve))
            .filter(|candidate| candidate.composition != leader)
            .collect();
        rest.sort_by(by_score);
        lineage.reserve = distinct(rest)
            .into_iter()
            .take(settings.members_per_lineage)
            .collect();
    }
}

fn by_score(first: &Candidate, second: &Candidate) -> std::cmp::Ordering {
    first.score.total_cmp(&second.score)
}

/// Move that marks the genes of the previous layout.
pub const PREVIOUS_OPERATION: &str = "previous";

pub fn search_layout(
    context: &EvaluationContext,
    previous: Option<Genes>,
    log: &mut dyn FnMut(&str),
) -> SearchOutcome {
    let graph = context.graph;
    let settings = &context.settings.search;
    let mut random = Random::new(settings.random_seed);
    let started = Instant::now();
    let cpu_started = ProcessTime::now();
    let threads = thread_count(settings.threads);
    let evaluation_limit = if settings.max_evaluations == 0 {
        usize::MAX
    } else {
        settings.max_evaluations
    };
    let mut evaluations = 0usize;
    let mut generation = 0usize;
    let mut trace = SearchTrace::default();
    let time_is_up = |evaluations: usize| {
        started.elapsed().as_secs_f64() >= settings.wall_budget_seconds
            || cpu_started.elapsed().as_secs_f64() >= settings.cpu_budget_seconds
            || evaluations >= evaluation_limit
    };

    // Batch evaluation: tasks with parents → candidates. The evaluation limit truncates the batch.
    // Lineage bound — the score of the worst member of a full lineage: a child surely worse than it will not enter the lineage
    // (the lineage already has that many distinct members no worse than the bound), so it is cut off before labels and dropped.
    let evaluate_batch = |items: Vec<(Genes, Option<&Candidate>, usize)>,
                          limits: &HashMap<usize, f64>,
                          evaluations: &mut usize,
                          trace: &mut SearchTrace|
     -> Vec<Candidate> {
        let room = evaluation_limit.saturating_sub(*evaluations);
        let items: Vec<(Genes, Option<&Candidate>, usize)> = items
            .into_iter()
            .take(room)
            .map(|(mut genes, parent, lineage)| {
                genes.normalize();
                (genes, parent, lineage)
            })
            .collect();
        let tasks: Vec<EvaluationTask> = items
            .iter()
            .map(|(genes, parent, lineage)| EvaluationTask {
                genes: genes.clone(),
                parent: parent.map(|parent| parent.summary.clone()),
                limit: limits.get(lineage).copied().unwrap_or(f64::INFINITY),
            })
            .collect();
        let summaries = evaluate_in_parallel(context, &tasks, threads);
        *evaluations += items.len();
        // Of the compactions of one parent only the best stays.
        let mut best_compaction: HashMap<usize, f64> = HashMap::new();
        let family = |genes: &Genes, parent: Option<&Candidate>| {
            // The leaders' probe is not a compaction of a defect: all its children stay.
            (genes.cause != "local" && genes.operation.starts_with("compact "))
                .then(|| parent.map_or(0, |parent| std::ptr::from_ref(parent) as usize))
        };
        for ((genes, parent, _), summary) in items.iter().zip(&summaries) {
            if let (Some(family), Some(summary)) = (family(genes, *parent), summary) {
                let best = best_compaction.entry(family).or_insert(f64::INFINITY);
                *best = best.min(summary.score.total);
            }
        }
        items
            .into_iter()
            .zip(summaries)
            .filter_map(|((mut genes, parent, lineage), summary)| {
                let kind = operation_kind(&genes.operation);
                let cause = operation_kind(&genes.cause);
                trace.operations.entry(kind.clone()).or_default().tried += 1;
                trace.causes.entry(cause.clone()).or_default().tried += 1;
                if !genes.picked.is_empty() {
                    trace.picks.entry(genes.picked.clone()).or_default().tried += 1;
                }
                // A cut-off child is worse than the lineage's worst member, and the parent is a member: it is no better than the parent.
                let summary = summary?;
                genes.changed_edges.clear();
                // The routing may have widened the set of relations split at their source: the genes keep its choice.
                genes.split_at_source.clone_from(&summary.split_at_source);
                let score = summary.score.total;
                if parent.is_some_and(|parent| score < parent.score - 1e-9) {
                    trace.operations.entry(kind).or_default().better_than_parent += 1;
                    trace.causes.entry(cause).or_default().better_than_parent += 1;
                    if !genes.picked.is_empty() {
                        trace.picks.entry(genes.picked.clone()).or_default().better_than_parent += 1;
                    }
                }
                if let Some(family) = family(&genes, parent) {
                    let best = best_compaction.get_mut(&family).expect("the family has a best score");
                    if score > *best {
                        return None;
                    }
                    // Of equal ones the first stays.
                    *best = f64::NEG_INFINITY;
                }
                if crate::evaluation::stats::enabled() {
                    genes.path = format!(
                        "{}\n      {score:7.1} {} | {} | {}",
                        parent.map_or("", |parent| parent.genes.path.as_str()),
                        genes.operation,
                        genes.cause,
                        genes.picked
                    );
                }
                Some(Candidate {
                    composition: genes.composition(),
                    genes,
                    summary: Arc::new(summary),
                    score,
                    lineage,
                    depth: parent.map_or(0, |parent| parent.depth + 1),
                })
            })
            .collect()
    };

    // Initial lineages: the best distinct of initial_population random layouts and the previous layout.
    // The previous one goes first to survive batch truncation; the random sequence does not depend on it.
    let mut initial: Vec<(Genes, Option<&Candidate>, usize)> = Vec::new();
    if let Some(mut genes) = previous {
        genes.operation = PREVIOUS_OPERATION.to_string();
        initial.push((genes, None, 0));
    }
    initial.extend((0..settings.initial_population).map(|_| {
        (
            initial_placement(graph, random.fork_seed(), &context.settings.placement),
            None,
            0,
        )
    }));
    // A layout that could not be brought to flow order does not enter the search.
    if !graph.flows.is_empty() {
        initial.retain(|(genes, _, _)| crate::placement::placement_is_valid(graph, genes));
    }
    let mut seeds = evaluate_batch(initial, &HashMap::new(), &mut evaluations, &mut trace);
    seeds.sort_by(by_score);
    if std::env::var_os("GENETIC_LINEAGES").is_some() {
        for seed in &seeds {
            let cells: Vec<String> = (0..graph.nodes.len())
                .map(|node| format!("{}:{},{}", graph.nodes[node].id, seed.genes.row[node], seed.genes.column[node]))
                .collect();
            eprintln!(
                "initial score {:.1} kinds {:?} split {:?} composition {} cells {}",
                seed.score,
                seed.genes.flow_kinds,
                seed.genes.split_fans,
                seed.composition,
                cells.join(" ")
            );
        }
    }
    let seeds = if settings.distinct_seed_compositions {
        distinct_compositions(seeds)
    } else {
        distinct(seeds)
    };
    let previous_rank = seeds
        .iter()
        .position(|candidate| candidate.genes.operation == PREVIOUS_OPERATION);
    let mut chosen: Vec<Candidate> = seeds.iter().take(settings.lineages).cloned().collect();
    // A previous layout worse than all selected still gets a lineage — instead of the last one.
    if let Some(rank) = previous_rank.filter(|&rank| rank >= chosen.len()) {
        if chosen.len() >= settings.lineages.max(1) {
            chosen.pop();
        }
        chosen.push(seeds[rank].clone());
    }
    if let Some(rank) = previous_rank {
        log(&format!(
            "previous layout: score {}, rank {} of {}",
            seeds[rank].score.round(),
            rank + 1,
            seeds.len()
        ));
    }
    let mut next_lineage_id = 0;
    let mut previous_lineage = None;
    let mut lineages: Vec<Lineage> = chosen
        .into_iter()
        .map(|mut candidate| {
            next_lineage_id += 1;
            candidate.lineage = next_lineage_id;
            if candidate.genes.operation == PREVIOUS_OPERATION {
                previous_lineage = Some(next_lineage_id);
            }
            trace.lineages.insert(
                next_lineage_id,
                LineageRecord {
                    id: next_lineage_id,
                    born_generation: 0,
                    died_generation: None,
                    death_cause: None,
                    origin: candidate.genes.operation.clone(),
                    history: vec![(0, candidate.score)],
                },
            );
            Lineage {
                id: next_lineage_id,
                best: candidate.score,
                history: vec![candidate.score],
                origin: candidate.composition.clone(),
                reserve: Vec::new(),
                members: vec![candidate],
                born_generation: 0,
            }
        })
        .collect();
    // Lineage log for debugging (`GENETIC_LINEAGES`): cells at birth and at death, the twin's lineage. Search unchanged.
    let lineage_log = std::env::var_os("GENETIC_LINEAGES").is_some();
    let cells_text = |genes: &Genes| {
        (0..graph.nodes.len())
            .map(|node| format!("{}:{},{}", graph.nodes[node].id, genes.row[node], genes.column[node]))
            .collect::<Vec<_>>()
            .join(" ")
    };
    if lineage_log {
        for lineage in &lineages {
            eprintln!(
                "lineage born {} gen 0 score {:.1} kinds {:?} split {:?} composition {} cells {}",
                lineage.id,
                lineage.best,
                lineage.members[0].genes.flow_kinds,
                lineage.members[0].genes.split_fans,
                lineage.origin,
                cells_text(&lineage.members[0].genes)
            );
        }
    }
    let mut best = lineages[0].members[0].clone();
    let record_improvement =
        |candidate: &Candidate, generation: usize, evaluations: usize, trace: &mut SearchTrace| {
            trace
                .operations
                .entry(operation_kind(&candidate.genes.operation))
                .or_default()
                .new_best += 1;
            trace
                .causes
                .entry(operation_kind(&candidate.genes.cause))
                .or_default()
                .new_best += 1;
            if !candidate.genes.picked.is_empty() {
                trace.picks.entry(candidate.genes.picked.clone()).or_default().new_best += 1;
            }
            trace.improvements.push(ImprovementRecord {
                generation,
                evaluations,
                milliseconds: started.elapsed().as_millis(),
                score: candidate.score,
                operation: candidate.genes.operation.clone(),
                cause: candidate.genes.cause.clone(),
                lineage: candidate.lineage,
                depth: candidate.depth,
                parts: parts_owned(&candidate.summary),
                genes: candidate.genes.clone(),
            });
        };
    record_improvement(&best, 0, evaluations, &mut trace);
    log(&format!(
        "start: {} layouts, {} lineages, best {}, {threads} threads",
        settings.initial_population,
        lineages.len(),
        best.score.round()
    ));

    let mut compacted = Compacted::new();
    let mut last_gain = 0;
    // The last generation in which any lineage alive improved its own best score.
    let mut last_lineage_gain = 0;
    let mut stopped_because = None;
    while !time_is_up(evaluations) {
        let (stagnant_since, what) = match settings.stagnation_of {
            StagnationOf::Best => (last_gain, "best score"),
            StagnationOf::Lineages => (last_lineage_gain, "every lineage"),
        };
        if settings.stop_after_stagnant_generations > 0
            && generation - stagnant_since >= settings.stop_after_stagnant_generations
        {
            let reason = format!("{what} unchanged for {} generations", settings.stop_after_stagnant_generations);
            log(&format!("stopped: {reason}"));
            stopped_because = Some(reason);
            break;
        }
        generation += 1;
        let bests_before: HashMap<usize, f64> = lineages.iter().map(|lineage| (lineage.id, lineage.best)).collect();
        // Children: a share per lineage, parents are lineage members in turn, mutations by the parent's defects.
        let quota = (settings.children_per_generation / lineages.len()).max(1);
        let mut items: Vec<(Genes, Option<&Candidate>, usize)> = Vec::new();
        for lineage in &lineages {
            let mut made = 0;
            let mut attempt = 0;
            while made < quota && attempt < quota * 4 {
                let parent = &lineage.members[attempt % lineage.members.len()];
                attempt += 1;
                for genes in offspring(context, parent, &mut random, &mut compacted) {
                    if made >= quota {
                        break;
                    }
                    items.push((genes, Some(parent), lineage.id));
                    made += 1;
                }
            }
        }
        // The leaders' probe: the best member of each leading lineage tries every unit one cell left and up.
        for lineage in lineages.iter().take(settings.leaders) {
            let parent = &lineage.members[0];
            for mut genes in crate::mutations::compact_steps(graph, &parent.genes) {
                genes.cause = "local".to_string();
                items.push((genes, Some(parent), lineage.id));
            }
        }
        let children_count = items
            .len()
            .min(evaluation_limit.saturating_sub(evaluations));
        let limits: HashMap<usize, f64> = lineages
            .iter()
            .filter(|lineage| lineage.members.len() >= settings.members_per_lineage)
            .map(|lineage| (lineage.id, lineage.members.last().expect("lineage is full").score))
            .collect();
        let children = evaluate_batch(items, &limits, &mut evaluations, &mut trace);
        let mut by_lineage: HashMap<usize, Vec<Candidate>> = HashMap::new();
        for child in children {
            by_lineage.entry(child.lineage).or_default().push(child);
        }
        for lineage in &mut lineages {
            let mut pool = std::mem::take(&mut lineage.members);
            pool.extend(by_lineage.remove(&lineage.id).unwrap_or_default());
            keep_members(lineage, pool, settings);
            lineage.history.push(lineage.best);
        }
        // Chains for the best members of leading lineages: variable-depth descent that may pass through worse layouts.
        if settings.chain_depth > 0 {
            lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
            for index in 0..settings.chain_leaders.min(lineages.len()) {
                if time_is_up(evaluations) {
                    break;
                }
                let start = lineages[index].members[0].clone();
                let lineage_id = lineages[index].id;
                if let Some(found) = chain_descent(
                    context,
                    &start,
                    &mut random,
                    &mut |items| {
                        let items: Vec<(Genes, Option<&Candidate>, usize)> = items
                            .iter()
                            .map(|(genes, parent)| (genes.clone(), Some(*parent), lineage_id))
                            .collect();
                        evaluate_batch(items, &HashMap::new(), &mut evaluations, &mut trace)
                    },
                    &|evaluations_now| time_is_up(evaluations_now),
                    &mut compacted,
                ) {
                    let lineage = &mut lineages[index];
                    let mut pool = std::mem::take(&mut lineage.members);
                    pool.push(found);
                    keep_members(lineage, pool, settings);
                    if let Some(last) = lineage.history.last_mut() {
                        *last = lineage.best;
                    }
                }
            }
        }
        lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
        if lineages.iter().any(|lineage| bests_before.get(&lineage.id).is_none_or(|&before| lineage.best < before - 1e-9)) {
            last_lineage_gain = generation;
        }
        if lineages[0].best < best.score - 1e-9 {
            best = lineages[0].members[0].clone();
            last_gain = generation;
            record_improvement(&best, generation, evaluations, &mut trace);
            log(&format!(
                "generation {generation}: best {} ({}), evaluations {evaluations}",
                best.score.round(),
                best.genes.operation
            ));
        }
        // Twins with `twins_lose_members`: a lineage loses the members and the reserve whose composition is the best
        // member's composition of a lineage above it, and goes on from the best of the rest. It dies only when nothing
        // is left. Its history then holds the score it goes on with.
        let mut killed = 0;
        if settings.twins_lose_members
            && (settings.twin_grace_generations == 0 || generation <= settings.twin_grace_generations)
        {
            let mut owners: HashMap<String, usize> = HashMap::new();
            let mut alive = Vec::new();
            for mut lineage in lineages {
                let mut pool = std::mem::take(&mut lineage.members);
                pool.extend(std::mem::take(&mut lineage.reserve));
                let twin_of = owners.get(&pool[0].composition).copied();
                let before = lineage.best;
                let last_cells = lineage_log.then(|| cells_text(&pool[0].genes));
                pool.retain(|candidate| !owners.contains_key(&candidate.composition));
                if pool.is_empty() {
                    if lineage_log {
                        eprintln!(
                            "lineage died {} gen {generation} score {before:.1} cause twin of the best lineage twin_of {} drifted {} own 0 cells {}",
                            lineage.id,
                            twin_of.map_or("-".to_string(), |owner| owner.to_string()),
                            true,
                            last_cells.unwrap_or_default()
                        );
                    }
                    killed += 1;
                    let record = trace
                        .lineages
                        .get_mut(&lineage.id)
                        .expect("lineage record exists");
                    record.history.push((generation, before));
                    record.died_generation = Some(generation);
                    record.death_cause = Some("twin of the best lineage".to_string());
                    continue;
                }
                keep_members(&mut lineage, pool, settings);
                if let Some(last) = lineage.history.last_mut() {
                    *last = lineage.best;
                }
                if lineage_log && let Some(owner) = twin_of {
                    eprintln!(
                        "lineage stripped {} gen {generation} score {before:.1} now {:.1} twin_of {owner} origin {} cells {}",
                        lineage.id,
                        lineage.best,
                        lineage.members[0].composition == lineage.origin,
                        cells_text(&lineage.members[0].genes)
                    );
                }
                owners.insert(lineage.members[0].composition.clone(), lineage.id);
                alive.push(lineage);
            }
            lineages = alive;
            lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
        }
        // Lineage death: stagnation and worse than the leaders; twins of the best.
        let leader_best = lineages[settings.leaders.min(lineages.len()) - 1].best;
        let mut seen_compositions = HashSet::new();
        let mut owners: HashMap<String, usize> = HashMap::new();
        let mut alive = Vec::new();
        for (rank, lineage) in lineages.into_iter().enumerate() {
            let composition = lineage.members[0].composition.clone();
            let mut death_cause = None;
            if seen_compositions.contains(&composition) {
                death_cause = Some("twin of the best lineage".to_string());
            } else if rank >= settings.leaders
                && generation - lineage.born_generation >= settings.lineage_grace_generations
            {
                let history = &lineage.history;
                let past = history[history
                    .len()
                    .saturating_sub(1 + settings.improvement_window_generations)];
                let gain = (past - lineage.best) / past.max(1.0);
                if gain < settings.min_improvement_share && lineage.best > leader_best {
                    death_cause = Some(format!(
                        "stagnation: {:.1}% over {} generations",
                        gain * 100.0,
                        settings.improvement_window_generations
                    ));
                }
            }
            if lineage_log && let Some(cause) = &death_cause {
                eprintln!(
                    "lineage died {} gen {generation} score {:.1} cause {cause} twin_of {} drifted {} own {} cells {}",
                    lineage.id,
                    lineage.best,
                    owners.get(&composition).map_or("-".to_string(), |owner| owner.to_string()),
                    composition != lineage.origin,
                    lineage
                        .members
                        .iter()
                        .filter(|member| !seen_compositions.contains(&member.composition))
                        .count(),
                    cells_text(&lineage.members[0].genes)
                );
            }
            owners.entry(composition.clone()).or_insert(lineage.id);
            seen_compositions.insert(composition);
            let record = trace
                .lineages
                .get_mut(&lineage.id)
                .expect("lineage record exists");
            record.history.push((generation, lineage.best));
            match death_cause {
                Some(cause) => {
                    killed += 1;
                    record.died_generation = Some(generation);
                    record.death_cause = Some(cause);
                }
                None => alive.push(lineage),
            }
        }
        lineages = alive;
        if lineage_log {
            for (rank, lineage) in lineages.iter().enumerate() {
                eprintln!(
                    "lineage alive {} gen {generation} rank {rank} score {:.1} kinds {:?} split {:?} cells {}",
                    lineage.id,
                    lineage.best,
                    lineage.members[0].genes.flow_kinds,
                    lineage.members[0].genes.split_fans,
                    cells_text(&lineage.members[0].genes)
                );
            }
        }
        let scores: Vec<f64> = lineages.iter().map(|lineage| lineage.best).collect();
        trace.generations.push(GenerationRecord {
            generation,
            evaluations,
            milliseconds: started.elapsed().as_millis(),
            lineages: lineages.len(),
            children: children_count,
            killed,
            best: scores.first().copied().unwrap_or(best.score),
            median: scores.get(scores.len() / 2).copied().unwrap_or(best.score),
            worst: scores.last().copied().unwrap_or(best.score),
            best_parts: parts_owned(&best.summary),
        });
    }

    // Finalists are the best members of leading lineages; the winner has the lowest score.
    let winner = lineages
        .iter()
        .take(settings.finalists.max(1))
        .map(|lineage| &lineage.members[0])
        .min_by(|first, second| by_score(first, second))
        .cloned()
        .unwrap_or(best);
    let stats = SearchStats {
        evaluations,
        generations: generation,
        milliseconds: started.elapsed().as_millis(),
        cpu_milliseconds: cpu_started.elapsed().as_millis(),
        threads,
        stopped_because,
    };
    if lineage_log {
        eprintln!("winner lineage {} score {:.1} cells {}", winner.lineage, winner.score, cells_text(&winner.genes));
    }
    if let Some(lineage) = previous_lineage {
        log(if winner.lineage == lineage {
            "the previous layout's lineage won"
        } else {
            "the previous layout's lineage lost"
        });
    }
    SearchOutcome {
        best: winner,
        trace,
        stats,
    }
}

/// Key of a defect: kind and culprits, to compare a defect before and after a move.
fn defect_key(defect: &Defect) -> String {
    let mut nodes = defect.nodes.clone();
    nodes.sort_unstable();
    let mut edges = defect.edges.clone();
    edges.sort_unstable();
    let mut containers = defect.containers.clone();
    containers.sort_unstable();
    format!("{}|{nodes:?}|{edges:?}|{containers:?}", defect.kind.name())
}

/// Chain: a variable-depth descent from a layout. The first step fixes one of its defects, picked by weight; every next
/// step fixes the defect that grew most against the start — the damage of the previous step. Each step keeps a beam of
/// the best chain_beam layouts, worse ones included. The best layout met on the way is returned if it beats the start.
fn chain_descent(
    context: &EvaluationContext,
    start: &Candidate,
    random: &mut Random,
    evaluate: &mut dyn FnMut(&[(Genes, &Candidate)]) -> Vec<Candidate>,
    time_is_up: &dyn Fn(usize) -> bool,
    compacted: &mut Compacted,
) -> Option<Candidate> {
    let graph = context.graph;
    let settings = &context.settings.search;
    let start_penalties: HashMap<String, f64> = start
        .summary
        .score
        .defects
        .iter()
        .map(|defect| (defect_key(defect), defect.penalty))
        .collect();
    let mut beam = vec![start.clone()];
    let mut found: Option<Candidate> = None;
    for depth in 0..settings.chain_depth {
        let mut items: Vec<(Genes, &Candidate)> = Vec::new();
        for state in &beam {
            let defects = &state.summary.score.defects;
            if defects.is_empty() {
                continue;
            }
            let worsened = (depth > 0)
                .then(|| {
                    defects
                        .iter()
                        .map(|defect| {
                            let before = start_penalties.get(&defect_key(defect)).copied().unwrap_or(0.0);
                            (defect, defect.penalty - before)
                        })
                        .filter(|(_, growth)| *growth > 1e-9)
                        .max_by(|first, second| first.1.total_cmp(&second.1))
                        .map(|(defect, _)| defect)
                })
                .flatten();
            let defect = match worsened {
                Some(defect) => defect,
                None => {
                    let (considered, weights) =
                        crate::defects::search_defects(graph, &state.genes, &state.summary.score, settings);
                    if considered.is_empty() {
                        continue;
                    }
                    considered[random.weighted_index(&weights)]
                }
            };
            for mut genes in defect_children(graph, &state.genes, &state.summary, defect, random, settings, compacted) {
                genes.cause = format!("chain {}", depth + 1);
                if settings.clear_avoided_on_move {
                    crate::mutations::drop_stale_avoided(&state.genes, &mut genes);
                }
                items.push((genes, state));
            }
        }
        if items.is_empty() {
            break;
        }
        let mut children = evaluate(&items);
        drop(items);
        children.sort_by(by_score);
        let children: Vec<Candidate> = distinct(children).into_iter().take(settings.chain_beam).collect();
        if children.is_empty() {
            break;
        }
        let bar = found.as_ref().map_or(start.score, |candidate| candidate.score);
        if children[0].score < bar - 1e-9 {
            found = Some(children[0].clone());
        }
        beam = children;
        if time_is_up(0) {
            break;
        }
    }
    found
}

/// Children of one parent: directed moves for its defects, then the random moves with their chances.
fn offspring(
    context: &EvaluationContext,
    parent: &Candidate,
    random: &mut Random,
    compacted: &mut Compacted,
) -> Vec<Genes> {
    let graph = context.graph;
    let settings = &context.settings.search;
    let (defects, weights) =
        crate::defects::search_defects(graph, &parent.genes, &parent.summary.score, settings);
    let mut made = Vec::new();
    let clear = settings.clear_avoided_on_move;
    let add = |genes: Vec<Genes>, cause: &str, made: &mut Vec<Genes>| {
        for mut child in genes {
            child.cause = cause.to_string();
            if clear {
                crate::mutations::drop_stale_avoided(&parent.genes, &mut child);
            }
            made.push(child);
        }
    };
    if !defects.is_empty() {
        for _ in 0..settings.defects_per_parent {
            let defect = defects[random.weighted_index(&weights)];
            let children = defect_children(
                graph,
                &parent.genes,
                &parent.summary,
                defect,
                random,
                settings,
                compacted,
            );
            add(children, defect.kind.name(), &mut made);
        }
    }
    // No random call of the whole compaction: `compact` answers the excessSpace defect. A layout with no defects is
    // still compacted.
    if defects.is_empty() {
        let children = compact_all_sides(graph, &parent.genes, settings, false);
        add(fresh_compactions(&parent.genes, children, compacted), "compact", &mut made);
    }
    // Swap two whole containers of one parent: jumps over the pit where one container drives
    // through the other. With zero chance the random sequence is unchanged.
    // A diagram without pairs of neighbouring containers does not roll the chance: its search does not change.
    // With `random_swap_containers = "off"` no random number is drawn.
    let pairs = crate::mutations::sibling_containers(graph);
    if settings.random_swap_containers == RandomCall::Chance
        && settings.random_swap_containers_chance > 0.0
        && !pairs.is_empty()
        && random.chance(settings.random_swap_containers_chance)
    {
        let (first, second) = *random.pick(&pairs);
        if let Some(child) = swap_containers(graph, &parent.genes, first, second) {
            add(vec![child], "random_swap_containers", &mut made);
        }
    }
    // Change of an auto flow's kind. A diagram without such flows does not roll the chance: its search does not change.
    // With `random_flow_kind = "off"` no random number is drawn.
    if settings.random_flow_kind == RandomCall::Chance
        && graph
            .flows
            .iter()
            .any(|flow| flow.kind == crate::flows::FlowKind::Auto)
        && random.chance(settings.random_flow_kind_chance)
        && let Some(child) = crate::mutations::change_flow_kind(graph, &parent.genes, random)
    {
        add(vec![child], "random_flow_kind", &mut made);
    }
    // The random call of the compaction: the outermost line of a random side goes inward — the `outer` scope. A zero
    // chance draws no random number: the search does not change.
    if settings.random_compact_chance > 0.0 && random.chance(settings.random_compact_chance) {
        let side = random.below(4);
        let (chain, near) = (settings.compact_chain_depth, settings.compact_reroute_near);
        // The units move towards the side opposite the pushed one.
        let pushes =
            crate::mutations::compact_variants(graph, &parent.genes, crate::mutations::CompactScope::Outer, (side + 2) % 4, chain, near);
        for child in pushes {
            made.push(Genes { cause: "random_compact".to_string(), ..child });
        }
    }
    if random.chance(settings.random_move_chance) {
        let node = random.below(graph.nodes.len());
        let defect = Defect {
            kind: DefectKind::Any,
            penalty: 1.0,
            nodes: vec![node],
            edges: Vec::new(),
            containers: Vec::new(),
            fan: None,
        };
        let children = mutations_for_defect(
            graph,
            &parent.genes,
            &parent.summary,
            &defect,
            random,
            settings,
        );
        add(children, "random_move", &mut made);
    }
    made
}
