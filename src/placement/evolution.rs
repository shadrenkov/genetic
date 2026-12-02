//! Genetic search without crossover, with selection by lineages.
//!
//! A lineage is one composition: an initial layout and its descendants. A lineage keeps several best members.
//! A generation is about children_per_generation children: each lineage gets its share, parents are its members,
//! children are mutations driven by the parent's defects.
//!
//! Evaluation runs in parallel: threads take tasks one by one from a shared counter and store each result in the
//! task's slot, so the result order does not depend on the thread count, and neither does the search.
//!
//! Lineage death: after a grace period a lineage dies if over a window of generations its best score improved by less than
//! min_improvement_share and it is not among the leaders. A twin lineage (its best member has the composition of a better
//! lineage's best member) dies too; during twin_grace_generations it only loses those members.
//! Shares of dead lineages go to survivors; search breadth comes from the initial seeding.
//!
//! A child whose genes a generation gave before is not evaluated again (`first_time`); it keeps its place in the
//! share of its lineage, so the generations of a search with little left to try are short.
//!
//! Stop (`search.stop_by`): on stagnation or on an evaluation count, so the result is a function of the spec, the
//! settings and the seed — identical on any machine, under any load and with any thread count. A CPU-time limit far
//! above a normal search stops only a runaway one, and says so. The off value `"time"` is the old rule: CPU time of
//! all threads, a fallback wall-clock limit or an evaluation count, whichever comes first; how many generations fit
//! in the time, and so the winner, then depends on the machine's speed and load.
//!
//! A previous layout carried onto the spec (previous.rs) is evaluated together with the initial ones and
//! always gets its own lineage: from then on it competes with the rest on equal terms.

use crate::contract::{Routes, Routing};
use crate::genes::{Genes, Laying};
use crate::hashing::{HashMap, HashSet};
use crate::placement::mutations::{
    Mutation, apply_mutation, compact_all_sides, mutations_for_defect, swap_containers,
};
use crate::parallel::{map_in_parallel, schedule, thread_count};
use crate::placement::seeding::initial_placement;
use crate::random::Random;
use crate::score::{Defect, DefectKind, ROUNDING};
use crate::settings::{SearchSettings, StopBy};
use cpu_time::ProcessTime;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

/// Evaluated candidate.
#[derive(Clone)]
pub struct Candidate<L> {
    pub genes: Laying,
    pub summary: Arc<L>,
    pub score: f64,
    pub composition: String,
    pub lineage: usize,
    pub depth: usize,
}

struct Lineage<L> {
    id: usize,
    members: Vec<Candidate<L>>,
    best: f64,
    history: Vec<f64>,
    born_generation: usize,
    /// Composition of the initial layout; only for the lineage log.
    origin: String,
    /// The best candidates of compositions other than the best member's that did not fit among the members. They take over when the twin rule removes members.
    reserve: Vec<Candidate<L>>,
}

/// Tally of one move kind: how many were tried, how many beat the parent, how many gave a new best score.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct OperationStats {
    pub tried: usize,
    pub better_than_parent: usize,
    pub new_best: usize,
    /// With `GENETIC_STATS`: the children whose composition the run had evaluated before.
    #[serde(default)]
    pub same_composition: usize,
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
    /// With `GENETIC_STATS`: the diversity of the lineages (`diversity`), the lineages alive born of a quick layout and
    /// whether the best is one of them; else 0, 0 and false.
    pub diversity: f64,
    pub quick_lineages: usize,
    pub best_from_quick: bool,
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
    pub genes: Laying,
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
    /// The meter of repeats, kept when `GENETIC_STATS` is set.
    #[serde(skip)]
    pub repeats: Option<Repeats>,
}

/// The meter of repeats: for every child of the search whether its genes, its slots and its composition were evaluated
/// before, and for a child with known genes its outcome against the one remembered for them.
#[derive(Debug, Clone, Default)]
pub struct Repeats {
    /// The best outcome of the genes evaluated so far by the hash of their layout-file form: the score, or none
    /// while they were only cut off.
    outcomes: HashMap<u64, Option<f64>>,
    slots: HashSet<u64>,
    compositions: HashSet<String>,
    pub counts: RepeatCounts,
    /// The best score of every slot layout evaluated, by the `layout_key` of the genes before their evaluation and
    /// after it — a reroute's child starts from its parent's genes after theirs.
    slot_best: HashMap<u64, f64>,
    /// The moves tried on a parent, by the parent's genes, its slot layout and its composition, with the move.
    tried_on_genes: HashSet<(u64, String)>,
    tried_on_slots: HashSet<(u64, String)>,
    tried_on_composition: HashSet<(String, String)>,
    /// The children by what a memory of known compositions would say of them (`Repeats::class`).
    pub known: BTreeMap<String, KnownTally>,
}

/// Children of one class of the memory of known compositions: their outcomes and the thread time of their evaluation.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct KnownTally {
    pub tried: usize,
    pub cut_off: usize,
    pub better_than_parent: usize,
    /// The child's slot layout had been evaluated before.
    pub known_slots: usize,
    /// Scored below the best score its slot layout had had before.
    pub slot_record: usize,
    /// The move that gave the best of the search at the end of a generation.
    pub new_best: usize,
    /// A move of the winner's chain of moves from its seed layout.
    pub in_winner_chain: usize,
    pub cpu_seconds: f64,
}

/// What a path line of a child carries after its move: the class of the memory of known compositions.
const KNOWN_TAG: &str = " | known ";

/// Children of the search, those with a parent, by what was evaluated before and by their outcome.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RepeatCounts {
    pub children: usize,
    /// Cut off by the bound of their lineage.
    pub cut_off: usize,
    pub better_than_parent: usize,
    pub same_genes: usize,
    pub same_slots: usize,
    pub same_composition: usize,
    /// The children with known genes by their outcome against the remembered one: the same score, a lower one, a
    /// higher one; cut off both times; scored before above the bound that cuts them now; the rest — scored now though
    /// only cut off before, or cut off now under a bound the remembered score was within.
    pub repeat_same_score: usize,
    pub repeat_cheaper: usize,
    pub repeat_dearer: usize,
    pub repeat_cut_off_both: usize,
    pub repeat_above_bound: usize,
    pub repeat_other: usize,
}

impl Repeats {
    /// One evaluated candidate: its genes, its parent's score, its own score or none when cut off, the bound it ran
    /// under. Candidates without a parent are remembered, not counted.
    /// Returns whether the composition was evaluated before.
    fn record(&mut self, genes: &Laying, parent: Option<f64>, score: Option<f64>, limit: f64) -> bool {
        let key = genes_key(genes);
        let new_slots = self.slots.insert(layout_key(genes));
        let new_composition = self.compositions.insert(genes.composition());
        let known = self.outcomes.get(&key).copied();
        if let Some(parent) = parent {
            let counts = &mut self.counts;
            counts.children += 1;
            counts.same_slots += usize::from(!new_slots);
            counts.same_composition += usize::from(!new_composition);
            match score {
                None => counts.cut_off += 1,
                Some(score) if score < parent - ROUNDING => counts.better_than_parent += 1,
                Some(_) => {}
            }
            if let Some(before) = known {
                counts.same_genes += 1;
                let tally = match (before, score) {
                    (Some(old), Some(new)) if (new - old).abs() <= ROUNDING => &mut counts.repeat_same_score,
                    (Some(old), Some(new)) if new < old => &mut counts.repeat_cheaper,
                    (Some(_), Some(_)) => &mut counts.repeat_dearer,
                    (None, None) => &mut counts.repeat_cut_off_both,
                    (Some(old), None) if old > limit => &mut counts.repeat_above_bound,
                    _ => &mut counts.repeat_other,
                };
                *tally += 1;
            }
        }
        let remembered = self.outcomes.entry(key).or_insert(score);
        if let Some(new) = score
            && remembered.is_none_or(|old| new < old)
        {
            *remembered = Some(new);
        }
        !new_composition
    }

    /// One evaluated child for the memory of known compositions, before `record` remembers it: whether its move — the
    /// operation's words — was tried before on its parent's genes, slot layout or composition; whether the child's own
    /// genes, slot layout or composition were evaluated before; whether a chain made it; whether it beat its slot
    /// layout's best score. Returns its class: `family | move | child | origin`.
    fn class<L: Routes>(&mut self, genes: &Laying, parent: &Candidate<L>, summary: Option<&L>, seconds: f64) -> String {
        let operation = genes.operation.clone();
        let fresh_genes = self.tried_on_genes.insert((genes_key(&parent.genes), operation.clone()));
        let fresh_slots = self.tried_on_slots.insert((layout_key(&parent.genes), operation.clone()));
        let fresh_composition = self.tried_on_composition.insert((parent.composition.clone(), operation));
        let level = if !fresh_genes {
            "move on same parent genes"
        } else if !fresh_slots {
            "move on same parent slots"
        } else if !fresh_composition {
            "move on same parent composition"
        } else {
            "new move"
        };
        let family = if genes.operation.starts_with("reroute") { "reroute" } else { "other" };
        let before = layout_key(genes);
        let known = self.slot_best.get(&before).copied();
        let slots_seen = known.is_some() || self.slots.contains(&before);
        let child = if self.outcomes.contains_key(&genes_key(genes)) {
            "child genes seen"
        } else if slots_seen {
            "child slots seen"
        } else if self.compositions.contains(&genes.composition()) {
            "child composition seen"
        } else {
            "new child"
        };
        let origin = if genes.cause.starts_with("chain") { "chain" } else { "generation" };
        let class = format!("{family} | {level} | {child} | {origin}");
        let tally = self.known.entry(class.clone()).or_default();
        tally.tried += 1;
        tally.cpu_seconds += seconds;
        tally.known_slots += usize::from(slots_seen);
        match summary {
            None => tally.cut_off += 1,
            Some(summary) => {
                let score = summary.score().total;
                tally.better_than_parent += usize::from(score < parent.score - ROUNDING);
                tally.slot_record += usize::from(known.is_some_and(|best| score < best - ROUNDING));
                let mut after = genes.clone();
                summary.keep(&mut after);
                for key in [before, layout_key(&after)] {
                    let best = self.slot_best.entry(key).or_insert(score);
                    *best = best.min(score);
                }
            }
        }
        class
    }

    /// Credits the classes of the moves that gave a new best — the last move of each improvement's path — and of the
    /// moves of the winner's path.
    fn credit<'a>(&mut self, winner: &str, improvements: impl Iterator<Item = &'a str>) {
        let class = |line: &str| line.split_once(KNOWN_TAG).map(|(_, class)| class.to_string());
        for path in improvements {
            if let Some(class) = path.lines().last().and_then(class) {
                self.known.entry(class).or_default().new_best += 1;
            }
        }
        for class in winner.lines().filter_map(class) {
            self.known.entry(class).or_default().in_winner_chain += 1;
        }
    }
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

pub struct SearchOutcome<L> {
    pub best: Candidate<L>,
    /// The other placements the picture may be: the search's other finalists, quick's other ends — each laid afresh
    /// with the best (`lay`), the cheapest laying wins. Distinct placements, the best's own left out.
    pub candidates: Vec<Laying>,
    pub trace: SearchTrace,
    pub stats: SearchStats,
}

/// The placement of genes — the slots, the flow kinds, the split and loose fans —, to tell placements apart.
fn placement_key(genes: &Laying) -> (Vec<i32>, Vec<i32>, Vec<usize>, Vec<usize>, Vec<crate::flows::FlowKind>) {
    (genes.row.clone(), genes.column.clone(), genes.split_fans.clone(), genes.loose_fans.clone(), genes.flow_kinds.clone())
}

/// The placements of the layouts other than the best's, each once.
fn other_placements(best: &Laying, layouts: impl Iterator<Item = Laying>) -> Vec<Laying> {
    let mut seen = vec![placement_key(best)];
    let mut others = Vec::new();
    for genes in layouts {
        let key = placement_key(&genes);
        if !seen.contains(&key) {
            seen.push(key);
            others.push(genes);
        }
    }
    others
}

/// Task: genes, the parent summary whose routes may be reused, and a score bound — a candidate known to be
/// worse than the bound is cut off before labels.
struct EvaluationTask<L> {
    genes: Laying,
    parent: Option<Arc<L>>,
    limit: f64,
}

fn parts_owned<L: Routes>(summary: &L) -> Vec<(String, f64)> {
    summary
        .score()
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
        ("compact", Some(scope)) if crate::placement::mutations::COMPACT_SCOPES.contains(&scope) => format!("{kind} {scope}"),
        _ => kind.to_string(),
    }
}

/// Compactions already given to the search: a layout and a compaction of it. `compact` has no random choice, so the
/// same parent would get the same children again.
type Compacted = HashSet<(u64, String)>;

/// The genes as a layout file keeps them, and their origin, hashed: two children with one key are one layout to
/// evaluate.
fn genes_key(genes: &Laying) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(genes).expect("genes serialize").hash(&mut hasher);
    genes.origin.hash(&mut hasher);
    hasher.finish()
}

/// Whether a generation gives these genes for the first time; they are remembered. A child with known genes is not
/// evaluated: the layout is a member already, or lost to better ones, or was cut off, and 99 of 100 would end the same.
fn first_time(known: &mut HashSet<u64>, genes: &mut Laying) -> bool {
    genes.normalize();
    known.insert(genes_key(genes))
}

/// What a compaction depends on: slots, added rails, split and loose fans, flow kinds.
fn layout_key(genes: &Laying) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (&genes.row, &genes.column, &genes.extra_row_rails, &genes.extra_column_rails, &genes.split_fans).hash(&mut hasher);
    format!("{:?}", genes.flow_kinds).hash(&mut hasher);
    if !genes.loose_fans.is_empty() {
        genes.loose_fans.hash(&mut hasher);
    }
    hasher.finish()
}

/// The best children the final passes evaluated and kept no better than their round's winner, by the search's estimate,
/// at most `search.final_candidates` of them: their placements join the picture's candidates, laid afresh like the
/// winner's, since the estimate on the winner's routes may misjudge a child its laying favours.
struct Rejected {
    count: usize,
    best: Vec<(f64, Laying)>,
}

impl Rejected {
    fn new(count: usize) -> Rejected {
        Rejected { count, best: Vec::new() }
    }

    /// A child no better than its round's winner, with its estimate: kept while it is among the cheapest; of equal ones the
    /// first.
    fn offer(&mut self, score: f64, genes: &Laying) {
        if self.best.len() == self.count && self.best.last().is_none_or(|(last, _)| score >= *last) {
            return;
        }
        let at = self.best.partition_point(|(other, _)| *other <= score);
        self.best.insert(at, (score, genes.clone()));
        self.best.truncate(self.count);
    }

    fn placements(self) -> impl Iterator<Item = Laying> {
        self.best.into_iter().map(|(_, genes)| genes)
    }
}

/// Leaves the compactions the search has not yet tried on this layout and remembers them. Other moves pass.
fn fresh_compactions(parent: &Laying, children: Vec<Laying>, compacted: &mut Compacted) -> Vec<Laying> {
    let key = layout_key(parent);
    children
        .into_iter()
        .filter(|child| !child.operation.starts_with("compact ") || compacted.insert((key, child.operation.clone())))
        .collect()
}

/// Children of a move for a defect. A compaction the layout has already had gives way to another move of the row.
fn defect_children(
    graph: &crate::graph::DiagramGraph,
    genes: &Laying,
    defect: &Defect,
    random: &mut Random,
    settings: &crate::settings::SearchSettings,
    compacted: &mut Compacted,
) -> Vec<Laying> {
    let moves = crate::placement::defects::move_chances(graph, genes, defect, settings);
    // A defect whose row leaves the search no move — a row of corrections alone, the defect a chain takes for having
    // grown — gives no child.
    if moves.is_empty() {
        return Vec::new();
    }
    let picked = crate::placement::defects::pick_move(&moves, random);
    let mut mutation = moves[picked].0;
    let mut children = apply_mutation(graph, genes, defect, mutation, random, settings);
    let compaction = matches!(mutation, Mutation::Compact);
    if compaction {
        children = fresh_compactions(genes, children, compacted);
    }
    // A compaction the layout has had, or a main move with no children, gives way to another move of the row.
    if children.is_empty() {
        let others: Vec<Mutation> = moves
            .iter()
            .enumerate()
            .filter(|(index, (other, _, _))| {
                if compaction { !matches!(other, Mutation::Compact) } else { *index != picked }
            })
            .map(|(_, (other, _, _))| *other)
            .collect();
        if !others.is_empty() {
            mutation = *random.pick(&others);
            children = apply_mutation(graph, genes, defect, mutation, random, settings);
        }
    }
    if crate::stats::enabled() {
        let row = crate::placement::defects::row_of(graph, genes, defect);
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
fn distinct<L: Routes>(candidates: Vec<Candidate<L>>) -> Vec<Candidate<L>> {
    let mut seen = HashSet::default();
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
fn distinct_compositions<L: Routes>(candidates: Vec<Candidate<L>>) -> Vec<Candidate<L>> {
    let mut seen = HashSet::default();
    candidates
        .into_iter()
        .filter(|candidate| {
            let fresh = seen.insert(candidate.composition.clone());
            fresh || candidate.genes.operation == PREVIOUS_OPERATION
        })
        .collect()
}

/// The diversity of the lineages: over every two of them, the share of the nodes whose slots differ between their best
/// members, the mean; 0 — one composition, 1 — every node elsewhere.
fn diversity<L: Routes>(lineages: &[Lineage<L>]) -> f64 {
    let bests: Vec<&Laying> = lineages.iter().map(|lineage| &lineage.members[0].genes).collect();
    let (mut sum, mut pairs) = (0.0, 0usize);
    for (index, first) in bests.iter().enumerate() {
        for second in &bests[index + 1..] {
            let moved = (0..first.row.len()).filter(|&node| first.row[node] != second.row[node] || first.column[node] != second.column[node]).count();
            sum += moved as f64 / first.row.len().max(1) as f64;
            pairs += 1;
        }
    }
    if pairs == 0 { 0.0 } else { sum / pairs as f64 }
}

/// A lineage keeps the best distinct candidates of the pool as members. The best of the rest whose composition differs
/// from the best member's go to the reserve.
fn keep_members<L: Routes>(lineage: &mut Lineage<L>, mut pool: Vec<Candidate<L>>, settings: &crate::settings::SearchSettings) {
    pool.sort_by(by_score);
    let mut pool = distinct(pool).into_iter();
    lineage.members = pool.by_ref().take(settings.members_per_lineage).collect();
    lineage.best = lineage.members[0].score;
    let leader = lineage.members[0].composition.clone();
    let mut rest: Vec<Candidate<L>> =
        pool.chain(std::mem::take(&mut lineage.reserve)).filter(|candidate| candidate.composition != leader).collect();
    rest.sort_by(by_score);
    lineage.reserve = distinct(rest).into_iter().take(settings.members_per_lineage).collect();
}

fn by_score<L: Routes>(first: &Candidate<L>, second: &Candidate<L>) -> std::cmp::Ordering {
    first.score.total_cmp(&second.score)
}

/// Move that marks the genes of the previous layout.
pub const PREVIOUS_OPERATION: &str = "previous";
/// The operation of a quick layout seeding the search (`search.quick_seeds`).
pub const QUICK_OPERATION: &str = "quick";
/// The operation of an initial layout of quick's rules with its forks drawn (`search.quick_drawn_share`).
const QUICK_DRAWN_OPERATION: &str = "quick drawn";

/// What stops a search besides stagnation (`search.stop_by`): an evaluation count, CPU time of all threads, wall time.
struct StopLimits {
    evaluations: usize,
    cpu_seconds: f64,
    wall_seconds: f64,
}

impl StopLimits {
    fn of(settings: &SearchSettings) -> StopLimits {
        let count = |limit: usize| if limit == 0 { usize::MAX } else { limit };
        match settings.stop_by {
            // `max_evaluations`, set by the caller, wins over the model's count; the time is an emergency stop.
            StopBy::Count => StopLimits {
                evaluations: count(if settings.max_evaluations > 0 {
                    settings.max_evaluations
                } else {
                    settings.count_evaluations
                }),
                cpu_seconds: settings.emergency_cpu_seconds,
                wall_seconds: f64::INFINITY,
            },
            StopBy::Time => StopLimits {
                evaluations: count(settings.max_evaluations),
                cpu_seconds: settings.cpu_budget_seconds,
                wall_seconds: settings.wall_budget_seconds,
            },
        }
    }
}

pub fn search_layout<R: Routing>(
    context: &R,
    previous: Option<Laying>,
    log: &mut dyn FnMut(&str),
) -> SearchOutcome<R::Laid> {
    let graph = context.graph();
    let settings = &context.settings().search;
    let mut random = Random::new(settings.random_seed);
    let started = Instant::now();
    let cpu_started = ProcessTime::now();
    let threads = thread_count(settings.threads);
    let limits = StopLimits::of(settings);
    let evaluation_limit = limits.evaluations;
    let mut evaluations = 0usize;
    let mut generation = 0usize;
    let mut trace = SearchTrace {
        repeats: crate::stats::enabled().then(Repeats::default),
        ..SearchTrace::default()
    };
    let out_of_time = || {
        started.elapsed().as_secs_f64() >= limits.wall_seconds
            || cpu_started.elapsed().as_secs_f64() >= limits.cpu_seconds
    };
    let time_is_up = |evaluations: usize| out_of_time() || evaluations >= evaluation_limit;
    schedule::start();

    // Batch evaluation: tasks with parents → candidates. The evaluation limit truncates the batch.
    // Lineage<R::Laid> bound — the score of the worst member of a full lineage: a child surely worse than it will not enter the lineage
    // (the lineage already has that many distinct members no worse than the bound), so it is cut off before labels and dropped.
    let evaluate_batch = |items: Vec<(Laying, Option<&Candidate<R::Laid>>, usize)>,
                          limits: &HashMap<usize, f64>,
                          evaluations: &mut usize,
                          trace: &mut SearchTrace|
     -> Vec<Candidate<R::Laid>> {
        let room = evaluation_limit.saturating_sub(*evaluations);
        let items: Vec<(Laying, Option<&Candidate<R::Laid>>, usize)> = items
            .into_iter()
            .take(room)
            .map(|(mut genes, parent, lineage)| {
                genes.normalize();
                (genes, parent, lineage)
            })
            .collect();
        let tasks: Vec<EvaluationTask<R::Laid>> = items
            .iter()
            .map(|(genes, parent, lineage)| EvaluationTask {
                genes: genes.clone(),
                parent: parent.map(|parent| parent.summary.clone()),
                limit: limits.get(lineage).copied().unwrap_or(f64::INFINITY),
            })
            .collect();
        let (summaries, seconds): (Vec<Option<R::Laid>>, Vec<f64>) =
            evaluate_timed(context, &tasks, threads).into_iter().unzip();
        // With `GENETIC_STATS`, the class of every child with a parent for its path line.
        let mut classes: Vec<Option<String>> = Vec::new();
        if let Some(repeats) = trace.repeats.as_mut() {
            for (((genes, parent, _), (task, summary)), seconds) in items.iter().zip(tasks.iter().zip(&summaries)).zip(&seconds) {
                let score = summary.as_ref().map(|summary| summary.score().total);
                classes.push(parent.map(|parent| repeats.class(genes, parent, summary.as_ref(), *seconds)));
                if repeats.record(genes, parent.map(|parent| parent.score), score, task.limit) && parent.is_some() {
                    trace.operations.entry(operation_kind(&genes.operation)).or_default().same_composition += 1;
                    trace.causes.entry(operation_kind(&genes.cause)).or_default().same_composition += 1;
                    if !genes.picked.is_empty() {
                        trace.picks.entry(genes.picked.clone()).or_default().same_composition += 1;
                    }
                }
            }
        }
        let mut classes = classes.into_iter();
        *evaluations += items.len();
        // Of the compactions of one parent only the best stays.
        let mut best_compaction: HashMap<usize, f64> = HashMap::default();
        let family = |genes: &Laying, parent: Option<&Candidate<R::Laid>>| {
            // The leaders' probe is not a compaction of a defect: all its children stay.
            (genes.cause != "local" && genes.operation.starts_with("compact "))
                .then(|| parent.map_or(0, |parent| std::ptr::from_ref(parent) as usize))
        };
        for ((genes, parent, _), summary) in items.iter().zip(&summaries) {
            if let (Some(family), Some(summary)) = (family(genes, *parent), summary) {
                let best = best_compaction.entry(family).or_insert(f64::INFINITY);
                *best = best.min(summary.score().total);
            }
        }
        items
            .into_iter()
            .zip(summaries)
            .filter_map(|((mut genes, parent, lineage), summary)| {
                let class = classes.next().flatten();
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
                // The routing may have widened the set of relations split at their source: the laying keeps its choice.
                summary.keep(&mut genes);
                let score = summary.score().total;
                if parent.is_some_and(|parent| score < parent.score - ROUNDING) {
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
                if crate::stats::enabled() {
                    genes.path = format!(
                        "{}\n      {score:7.1} {} | {} | {}{}",
                        parent.map_or("", |parent| parent.genes.path.as_str()),
                        genes.operation,
                        genes.cause,
                        genes.picked,
                        class.map(|class| format!("{KNOWN_TAG}{class}")).unwrap_or_default()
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
    let mut initial: Vec<(Laying, Option<&Candidate<R::Laid>>, usize)> = Vec::new();
    if let Some(mut genes) = previous {
        genes.operation = PREVIOUS_OPERATION.to_string();
        initial.push((genes, None, 0));
    }
    // `search.quick_seeds`: the layouts of the quick mode after its descent stand in the pool in place of as many random
    // layouts, after the previous one, and each gets a lineage; their evaluations count among the search's.
    let quick_seeds: Vec<Laying> = if settings.quick_seeds {
        let (layouts, _, _, spent) = quick_descended(context, 1, &mut |_| {});
        evaluations += spent;
        layouts
            .into_iter()
            .map(|layout| {
                let mut genes = layout.genes;
                genes.operation = QUICK_OPERATION.to_string();
                genes
            })
            .collect()
    } else {
        Vec::new()
    };
    // `search.quick_drawn_share`: that share of the initial layouts built by quick's rules, their forks drawn, each
    // from a seed of the main sequence; at zero nothing is drawn.
    let drawn_count = (settings.initial_population as f64 * settings.quick_drawn_share).round() as usize;
    let drawn: Vec<Laying> = (0..drawn_count)
        .map(|_| random.fork_seed())
        .map(|seed| crate::placement::seeding::quick_placement_drawn(graph, seed, &context.settings().placement, &context.settings().quick))
        .filter(|genes| crate::placement::seeding::placement_is_valid(graph, genes))
        .map(|genes| Laying::from(Genes { operation: QUICK_DRAWN_OPERATION.to_string(), ..genes }))
        .collect();
    let random_layouts = settings.initial_population.saturating_sub(quick_seeds.len() + drawn.len());
    initial.extend(quick_seeds.into_iter().map(|genes| (genes, None, 0)));
    initial.extend(drawn.into_iter().map(|genes| (genes, None, 0)));
    initial.extend((0..random_layouts).map(|_| {
        (
            Laying::from(initial_placement(graph, random.fork_seed(), &context.settings().placement)),
            None,
            0,
        )
    }));
    // A layout that could not be brought to flow order does not enter the search.
    if !graph.flows.is_empty() {
        initial.retain(|(genes, _, _)| crate::placement::seeding::placement_is_valid(graph, genes));
    }
    let mut seeds = evaluate_batch(initial, &HashMap::default(), &mut evaluations, &mut trace);
    seeds.sort_by(by_score);
    if std::env::var_os("GENETIC_LINEAGES").is_some() {
        for seed in &seeds {
            let slots: Vec<String> = (0..graph.real_nodes)
                .map(|node| format!("{}:{},{}", graph.nodes[node].id, seed.genes.row[node], seed.genes.column[node]))
                .collect();
            eprintln!(
                "initial score {:.1} kinds {:?} split {:?} composition {} slots {}",
                seed.score,
                seed.genes.flow_kinds,
                seed.genes.split_fans,
                seed.composition,
                slots.join(" ")
            );
        }
    }
    let seeds = distinct_compositions(seeds);
    let previous_rank = seeds
        .iter()
        .position(|candidate| candidate.genes.operation == PREVIOUS_OPERATION);
    let mut chosen: Vec<Candidate<R::Laid>> = seeds.iter().take(settings.lineages).cloned().collect();
    // A previous layout worse than all selected still gets a lineage — instead of the last one.
    if let Some(rank) = previous_rank.filter(|&rank| rank >= chosen.len()) {
        if chosen.len() >= settings.lineages.max(1) {
            chosen.pop();
        }
        chosen.push(seeds[rank].clone());
    }
    // A quick layout that did not make it gets a lineage too, in place of the last one that is neither the previous
    // layout nor a quick one.
    for (rank, candidate) in seeds.iter().enumerate().filter(|(_, candidate)| candidate.genes.operation == QUICK_OPERATION) {
        // Compositions are distinct among the seeds: one of the chosen with it is this layout.
        if chosen.iter().any(|chosen| chosen.composition == candidate.composition) {
            continue;
        }
        let kept = |chosen: &Candidate<R::Laid>| chosen.genes.operation == QUICK_OPERATION || chosen.genes.operation == PREVIOUS_OPERATION;
        if chosen.len() >= settings.lineages.max(1)
            && let Some(last) = chosen.iter().rposition(|chosen| !kept(chosen))
        {
            chosen.remove(last);
        }
        chosen.push(candidate.clone());
        log(&format!("quick layout: score {}, rank {} of {}", candidate.score.round(), rank + 1, seeds.len()));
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
    let mut lineages: Vec<Lineage<R::Laid>> = chosen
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
    // Lineage<R::Laid> log for debugging (`GENETIC_LINEAGES`): slots at birth and at death, the twin's lineage. Search unchanged.
    let lineage_log = std::env::var_os("GENETIC_LINEAGES").is_some();
    let slots_text = |genes: &Laying| {
        (0..graph.real_nodes)
            .map(|node| format!("{}:{},{}", graph.nodes[node].id, genes.row[node], genes.column[node]))
            .collect::<Vec<_>>()
            .join(" ")
    };
    if lineage_log {
        for lineage in &lineages {
            eprintln!(
                "lineage born {} gen 0 score {:.1} kinds {:?} split {:?} composition {} slots {}",
                lineage.id,
                lineage.best,
                lineage.members[0].genes.flow_kinds,
                lineage.members[0].genes.split_fans,
                lineage.origin,
                slots_text(&lineage.members[0].genes)
            );
        }
    }
    let mut best = lineages[0].members[0].clone();
    let record_improvement =
        |candidate: &Candidate<R::Laid>, generation: usize, evaluations: usize, trace: &mut SearchTrace| {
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
                parts: parts_owned(candidate.summary.as_ref()),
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

    let mut compacted = Compacted::default();
    // The genes of the children the generations gave. A chain neither reads nor fills it: a known layout is a step
    // of its way, and it evaluates without a bound.
    let mut known: HashSet<u64> = HashSet::default();
    // The layouts the chains evaluated, by their layings (`search.chain_cache_size`): a chain that meets one again takes
    // it from here instead of evaluating it anew.
    let mut chain_cache: HashMap<u64, Candidate<R::Laid>> = HashMap::default();
    // The evaluation of the steps of chains, each item with its lineage: the cache first when it is on, the rest as
    // one batch without a bound; the children in the order of the items, those a compaction of the same parent beat
    // left out.
    let evaluate_chains = |items: Vec<(Laying, &Candidate<R::Laid>, usize)>,
                           chain_cache: &mut HashMap<u64, Candidate<R::Laid>>,
                           evaluations: &mut usize,
                           trace: &mut SearchTrace|
     -> Vec<Candidate<R::Laid>> {
        let cache_size = settings.chain_cache_size;
        if cache_size == 0 {
            let items = items.into_iter().map(|(genes, parent, lineage)| (genes, Some(parent), lineage)).collect();
            return evaluate_batch(items, &HashMap::default(), evaluations, trace);
        }
        // A layout met before comes from the cache; the others are evaluated, in their order.
        let keyed: Vec<(u64, Laying, &Candidate<R::Laid>, usize)> = items
            .into_iter()
            .map(|(mut genes, parent, lineage)| {
                genes.normalize();
                (genes_key(&genes), genes, parent, lineage)
            })
            .collect();
        let fresh_items: Vec<&(u64, Laying, &Candidate<R::Laid>, usize)> =
            keyed.iter().filter(|(key, ..)| !chain_cache.contains_key(key)).collect();
        let fresh: Vec<(Laying, Option<&Candidate<R::Laid>>, usize)> =
            fresh_items.iter().map(|(_, genes, parent, lineage)| (genes.clone(), Some(*parent), *lineage)).collect();
        let evaluated = evaluate_batch(fresh, &HashMap::default(), evaluations, trace);
        if chain_cache.len() + evaluated.len() > cache_size {
            chain_cache.clear();
        }
        // The evaluated ones come back in the order given, those a compaction of the same parent beat left out: each
        // is matched to the next item of its slots and its move.
        let mut found: HashMap<u64, Candidate<R::Laid>> = HashMap::default();
        let mut evaluated = evaluated.into_iter().peekable();
        for (key, genes, _, _) in fresh_items {
            let matches = evaluated.peek().is_some_and(|candidate| {
                candidate.genes.row == genes.row
                    && candidate.genes.column == genes.column
                    && candidate.genes.operation == genes.operation
            });
            if matches && let Some(candidate) = evaluated.next() {
                found.insert(*key, candidate.clone());
                chain_cache.insert(*key, candidate);
            }
        }
        keyed
            .into_iter()
            .filter_map(|(key, _, parent, lineage)| {
                let hit = !found.contains_key(&key);
                let mut candidate = found.get(&key).or_else(|| chain_cache.get(&key)).cloned()?;
                if hit {
                    crate::stats::add(&crate::stats::CHAIN_HITS, 1);
                }
                candidate.lineage = lineage;
                candidate.depth = parent.depth + 1;
                Some(candidate)
            })
            .collect()
    };
    // The last generation in which any lineage alive improved its own best score.
    let mut last_lineage_gain = 0;
    // The last generation that improved the best score of the search.
    let mut last_best_gain = 0;
    let mut stopped_because = None;
    while !time_is_up(evaluations) {
        // Stagnation: no lineage alive improved its own best score.
        let (stagnant_since, what) = (last_lineage_gain, "every lineage");
        if settings.stop_after_stagnant_generations > 0
            && generation - stagnant_since >= settings.stop_after_stagnant_generations
        {
            stopped_because =
                Some(format!("{what} unchanged for {} generations", settings.stop_after_stagnant_generations));
            break;
        }
        // The best unchanged (`search.stop_after_best_stagnant_generations`): lineages behind it may still go down,
        // but the passes after the search are left to finish the winner.
        let best_stagnant = settings.stop_after_best_stagnant_generations;
        if best_stagnant > 0 && generation - last_best_gain >= best_stagnant {
            stopped_because = Some(format!("the best unchanged for {best_stagnant} generations"));
            break;
        }
        generation += 1;
        schedule::phase("generation");
        let bests_before: HashMap<usize, f64> = lineages.iter().map(|lineage| (lineage.id, lineage.best)).collect();
        // Children: a share per lineage, parents are lineage members in turn, mutations by the parent's defects.
        let quota = (settings.children_per_generation / lineages.len()).max(1);
        let mut items: Vec<(Laying, Option<&Candidate<R::Laid>>, usize)> = Vec::new();
        for lineage in &lineages {
            let mut made = 0;
            let mut attempt = 0;
            while made < quota && attempt < quota * 4 {
                let parent = &lineage.members[attempt % lineage.members.len()];
                attempt += 1;
                for mut genes in offspring(context, parent, &mut random, &mut compacted) {
                    if made >= quota {
                        break;
                    }
                    // A child with a known laying keeps its place in the share: a lineage that repeats itself spends less.
                    made += 1;
                    if first_time(&mut known, &mut genes) {
                        items.push((genes, Some(parent), lineage.id));
                    }
                }
            }
        }
        // The leaders' probe: the best member of each leading lineage tries every unit one slot left and up.
        for lineage in lineages.iter().take(settings.leaders) {
            let parent = &lineage.members[0];
            for mut genes in crate::placement::mutations::compact_steps(graph, &parent.genes) {
                genes.cause = "local".to_string();
                if first_time(&mut known, &mut genes) {
                    items.push((genes, Some(parent), lineage.id));
                }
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
        let mut by_lineage: HashMap<usize, Vec<Candidate<R::Laid>>> = HashMap::default();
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
        schedule::phase("chains");
        if settings.chain_depth > 0 {
            lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
            let leaders = settings.chain_leaders.min(lineages.len());
            let mut chains: Vec<Chain<R::Laid>> = Vec::new();
            if settings.chain_lockstep {
                // `search.chain_lockstep`: a seed for every chain from the main sequence, in the leaders' order; the
                // steps of one depth of all chains built here in that order and evaluated as one batch. What the
                // chains share — the compactions tried, the cache, the count — is read and changed only here, between
                // the batches, in the leaders' order: the result depends on the seeds alone, not on the threads.
                let mut randoms: Vec<Random> = (0..leaders).map(|_| Random::new(random.fork_seed())).collect();
                chains = lineages[..leaders].iter().map(|lineage| Chain::new(&lineage.members[0])).collect();
                for depth in 0..settings.chain_depth {
                    if time_is_up(evaluations) {
                        break;
                    }
                    let mut items: Vec<(Laying, &Candidate<R::Laid>, usize)> = Vec::new();
                    let mut stepped = vec![false; leaders];
                    for (index, (chain, random)) in chains.iter().zip(&mut randoms).enumerate() {
                        if chain.ended {
                            continue;
                        }
                        let lineage_id = lineages[index].id;
                        let step = chain.step(context, depth, random, &mut compacted);
                        stepped[index] = !step.is_empty();
                        items.extend(step.into_iter().map(|(genes, parent)| (genes, parent, lineage_id)));
                    }
                    if items.is_empty() {
                        break;
                    }
                    let children = evaluate_chains(items, &mut chain_cache, &mut evaluations, &mut trace);
                    let mut by_lineage: HashMap<usize, Vec<Candidate<R::Laid>>> = HashMap::default();
                    for child in children {
                        by_lineage.entry(child.lineage).or_default().push(child);
                    }
                    for (index, chain) in chains.iter_mut().enumerate() {
                        if !chain.ended {
                            let children = by_lineage.remove(&lineages[index].id).unwrap_or_default();
                            chain.ended = !stepped[index] || !chain.take(children, settings.chain_beam);
                        }
                    }
                }
            } else {
                for index in 0..leaders {
                    if time_is_up(evaluations) {
                        break;
                    }
                    let lineage_id = lineages[index].id;
                    let mut chain = Chain::new(&lineages[index].members[0]);
                    for depth in 0..settings.chain_depth {
                        let step = chain.step(context, depth, &mut random, &mut compacted);
                        if step.is_empty() {
                            break;
                        }
                        let items = step.into_iter().map(|(genes, parent)| (genes, parent, lineage_id)).collect();
                        let children = evaluate_chains(items, &mut chain_cache, &mut evaluations, &mut trace);
                        if !chain.take(children, settings.chain_beam) || out_of_time() {
                            break;
                        }
                    }
                    chains.push(chain);
                }
            }
            // The best layout of each chain joins its lineage if it beat the start.
            for (index, chain) in chains.into_iter().enumerate() {
                if let Some(found) = chain.found {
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
        if lineages.iter().any(|lineage| bests_before.get(&lineage.id).is_none_or(|&before| lineage.best < before - ROUNDING)) {
            last_lineage_gain = generation;
        }
        if lineages[0].best < best.score - ROUNDING {
            last_best_gain = generation;
            best = lineages[0].members[0].clone();
            record_improvement(&best, generation, evaluations, &mut trace);
            log(&format!(
                "generation {generation}: best {} ({}), evaluations {evaluations}",
                best.score.round(),
                best.genes.operation
            ));
        }
        // Twins: a lineage loses the members and the reserve whose composition is the best
        // member's composition of a lineage above it, and goes on from the best of the rest. It dies only when nothing
        // is left. Its history then holds the score it goes on with.
        let mut killed = 0;
        if settings.twin_grace_generations == 0 || generation <= settings.twin_grace_generations {
            let mut owners: HashMap<String, usize> = HashMap::default();
            let mut alive = Vec::new();
            for mut lineage in lineages {
                let mut pool = std::mem::take(&mut lineage.members);
                pool.extend(std::mem::take(&mut lineage.reserve));
                let twin_of = owners.get(&pool[0].composition).copied();
                let before = lineage.best;
                let last_slots = lineage_log.then(|| slots_text(&pool[0].genes));
                pool.retain(|candidate| !owners.contains_key(&candidate.composition));
                if pool.is_empty() {
                    if lineage_log {
                        eprintln!(
                            "lineage died {} gen {generation} score {before:.1} cause twin of the best lineage twin_of {} drifted {} own 0 slots {}",
                            lineage.id,
                            twin_of.map_or("-".to_string(), |owner| owner.to_string()),
                            true,
                            last_slots.unwrap_or_default()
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
                        "lineage stripped {} gen {generation} score {before:.1} now {:.1} twin_of {owner} origin {} slots {}",
                        lineage.id,
                        lineage.best,
                        lineage.members[0].composition == lineage.origin,
                        slots_text(&lineage.members[0].genes)
                    );
                }
                owners.insert(lineage.members[0].composition.clone(), lineage.id);
                alive.push(lineage);
            }
            lineages = alive;
            lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
        }
        // Lineage<R::Laid> death: stagnation and worse than the leaders; twins of the best.
        let leader_best = lineages[settings.leaders.min(lineages.len()) - 1].best;
        let mut seen_compositions = HashSet::default();
        let mut owners: HashMap<String, usize> = HashMap::default();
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
                    "lineage died {} gen {generation} score {:.1} cause {cause} twin_of {} drifted {} own {} slots {}",
                    lineage.id,
                    lineage.best,
                    owners.get(&composition).map_or("-".to_string(), |owner| owner.to_string()),
                    composition != lineage.origin,
                    lineage
                        .members
                        .iter()
                        .filter(|member| !seen_compositions.contains(&member.composition))
                        .count(),
                    slots_text(&lineage.members[0].genes)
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
        // `search.fold_generation`: the best member's band chains folded in line at each turn (`mutations::fold_children`);
        // the cheapest fold starts a lineage of its own — no single move leads from a chain that turns to one in line.
        if generation == settings.fold_generation && !lineages.is_empty() {
            let folds = crate::placement::mutations::fold_children(graph, &lineages[0].members[0].genes);
            let mut born = evaluate_batch(folds.into_iter().map(|genes| (genes, None, 0)).collect(), &HashMap::default(), &mut evaluations, &mut trace);
            born.sort_by(by_score);
            if let Some(mut candidate) = born.into_iter().next() {
                next_lineage_id += 1;
                candidate.lineage = next_lineage_id;
                let origin = candidate.genes.operation.clone();
                trace.lineages.insert(next_lineage_id, LineageRecord { id: next_lineage_id, born_generation: generation, died_generation: None, death_cause: None, origin, history: vec![(generation, candidate.score)] });
                if lineage_log {
                    eprintln!("lineage born {next_lineage_id} gen {generation} score {:.1} slots {}", candidate.score, slots_text(&candidate.genes));
                }
                let (best, origin) = (candidate.score, candidate.composition.clone());
                lineages.push(Lineage { id: next_lineage_id, best, history: vec![best], origin, reserve: Vec::new(), members: vec![candidate], born_generation: generation });
                lineages.sort_by(|first, second| first.best.total_cmp(&second.best));
            }
        }
        if lineage_log {
            for (rank, lineage) in lineages.iter().enumerate() {
                eprintln!(
                    "lineage alive {} gen {generation} rank {rank} score {:.1} kinds {:?} split {:?} slots {}",
                    lineage.id,
                    lineage.best,
                    lineage.members[0].genes.flow_kinds,
                    lineage.members[0].genes.split_fans,
                    slots_text(&lineage.members[0].genes)
                );
            }
        }
        let scores: Vec<f64> = lineages.iter().map(|lineage| lineage.best).collect();
        let metered = crate::stats::enabled();
        let from_quick = |lineage: &Lineage<R::Laid>| {
            trace.lineages.get(&lineage.id).is_some_and(|record| record.origin.starts_with(QUICK_OPERATION))
        };
        let quick_lineages = if metered { lineages.iter().filter(|lineage| from_quick(lineage)).count() } else { 0 };
        let best_from_quick = metered && lineages.first().is_some_and(from_quick);
        let diversity = if metered { diversity(&lineages) } else { 0.0 };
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
            best_parts: parts_owned(best.summary.as_ref()),
            diversity,
            quick_lineages,
            best_from_quick,
        });
    }

    // The stop that is not stagnation: the evaluation count first — it is the same on every run —, then the time.
    if stopped_because.is_none() {
        if evaluations >= evaluation_limit {
            stopped_because = Some(format!("evaluation limit {evaluation_limit}"));
        } else if out_of_time() {
            let reason = format!(
                "time limit, {:.0} s of CPU and {:.0} s of wall clock: the result depends on the machine",
                cpu_started.elapsed().as_secs_f64(),
                started.elapsed().as_secs_f64()
            );
            crate::notes::say(format!("warning: the search stopped on the {reason}"));
            stopped_because = Some(reason);
        }
    }
    if let Some(reason) = &stopped_because {
        log(&format!("stopped: {reason}"));
    }

    // Finalists are the best members of leading lineages; the winner has the lowest score. The search laid each fan
    // tree in one shape (`search.one_tree_shape`): every finalist first gets every shape of its trees
    // (`search.final_tree_shapes`), so a composition is not lost for a shape the search did not try.
    // Finalists are the best members of leading lineages; the cheapest by the search's estimate goes through the passes
    // that move nodes. The routes are no part of the result: the picture lays the placement afresh (`lay`), this one
    // and the other finalists', and the cheapest laying wins.
    let finalists: Vec<Candidate<R::Laid>> = lineages.iter().take(settings.finalists.max(1)).map(|lineage| lineage.members[0].clone()).collect();
    let winner = finalists.iter().cloned().min_by(by_score).unwrap_or(best);
    schedule::phase("final: refolds");
    let mut rejected = Rejected::new(settings.final_candidates);
    let winner = final_refolds(context, winner, threads, &mut evaluations, log, &mut rejected);
    schedule::phase("final: compactions");
    let winner = final_compactions(context, winner, threads, &mut evaluations, log, &mut rejected);
    let flow = flow_candidates(context, &winner.genes);
    let candidates = other_placements(&winner.genes, flow.into_iter().chain(finalists.into_iter().map(|finalist| finalist.genes)).chain(rejected.placements()));
    schedule::phase("after the passes");
    schedule::finish();
    if let Some(repeats) = trace.repeats.as_mut() {
        repeats.credit(&winner.genes.path, trace.improvements.iter().map(|record| record.genes.path.as_str()));
    }
    let stats = SearchStats {
        evaluations,
        generations: generation,
        milliseconds: started.elapsed().as_millis(),
        cpu_milliseconds: cpu_started.elapsed().as_millis(),
        threads,
        stopped_because,
    };
    if lineage_log {
        eprintln!("winner lineage {} score {:.1} slots {}", winner.lineage, winner.score, slots_text(&winner.genes));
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
        candidates,
        trace,
        stats,
    }
}

/// The layouts of the quick mode before its finishing passes, with the evaluations they took: the variants of the quick
/// placement (`seeding::quick_placement`) — no group folded, at most two or three bands, bands filled up to the
/// width; with `auto` flows, every such flow to the right or down —, each evaluated once; the
/// `quick.descended_variants` cheapest, each carried down by the targeted descent, in that order.
///
/// With a `beam` above 1 (`quick.first_beam`) a descent that ends in a minimum before its rounds are spent also gives
/// the next best children of its first round that beat the placement, up to `beam − 1` of them — the runners-up; once
/// every variant is descended as with a beam of 1, each runner-up is carried down the rest of the way in turn. Their
/// ends come second, apart from the variants' own: those run first and see only their own layouts as known, so they
/// are the ends of a beam of 1. Third, with `quick.laid_starts`, the start placements of the variants carried down,
/// as evaluated, whose rough score is no worse than their end's.
pub fn quick_descended<R: Routing>(context: &R, beam: usize, log: &mut dyn FnMut(&str)) -> (Vec<Candidate<R::Laid>>, Vec<Candidate<R::Laid>>, Vec<Candidate<R::Laid>>, usize) {
    use crate::flows::FlowKind;
    use crate::placement::seeding::{QuickVariant, quick_placement};
    let settings = &context.settings();
    let prices = crate::placement::proxy::Rough::new(context.graph(), context.sizes(), context.settings());
    let threads = thread_count(settings.search.threads);
    let seed = settings.search.random_seed;
    let graph = context.graph();
    let flows: Vec<Option<FlowKind>> = if graph.flows.iter().any(|flow| flow.kind == FlowKind::Auto) {
        vec![Some(FlowKind::LeftToRight), Some(FlowKind::TopToBottom)]
    } else {
        vec![None]
    };
    let mut seen = HashSet::default();
    let mut variants: Vec<(QuickVariant, Laying)> = Vec::new();
    for max_bands in (0..=settings.quick.max_bands).filter(|&bands| bands != 0 || settings.quick.filled_bands) {
        for &auto_flow in &flows {
            for transpose_frames in [false, true].into_iter().take(if graph.containers.is_empty() { 1 } else { 2 }) {
                let variant = QuickVariant { max_bands, auto_flow, transpose_frames };
                let mut genes = Laying::from(quick_placement(graph, seed, &settings.placement, &settings.quick, variant));
                genes.normalize();
                // A transposed frame may break a flow or a rigid group: such a variant is left out.
                if crate::placement::seeding::placement_is_valid(graph, &genes) && seen.insert(genes_key(&genes)) {
                    variants.push((variant, genes));
                }
            }
        }
    }
    // With the rough score the variants are ranked by it, and only those the descent takes are scored in full.
    if settings.quick.rough_finalists > 0 {
        let mut ranked: Vec<(f64, (QuickVariant, Laying))> =
            variants.into_iter().map(|variant| (crate::placement::proxy::rough_score(&prices, &variant.1), variant)).collect();
        ranked.sort_by(|first, second| first.0.total_cmp(&second.0));
        variants = ranked.into_iter().take(settings.quick.descended_variants.max(1)).map(|(_, variant)| variant).collect();
    }
    let tasks: Vec<EvaluationTask<R::Laid>> = variants
        .iter()
        .map(|(_, genes)| EvaluationTask { genes: genes.clone(), parent: None, limit: f64::INFINITY })
        .collect();
    let summaries = evaluate_in_parallel(context, &tasks, threads);
    let mut evaluations = tasks.len();
    let mut placed: Vec<(QuickVariant, Laying, R::Laid)> = variants
        .into_iter()
        .zip(summaries)
        .map(|((variant, genes), summary)| (variant, genes, summary.expect("a task with no bound is evaluated")))
        .collect();
    // The cheapest placements go down; the order of the variants settles a tie.
    placed.sort_by(|first, second| first.2.score().total.total_cmp(&second.2.score().total));
    placed.truncate(settings.quick.descended_variants.max(1));
    let mut descended: Vec<Candidate<R::Laid>> = Vec::new();
    let mut known = HashSet::default();
    let mut runners: Vec<(QuickVariant, Candidate<R::Laid>)> = Vec::new();
    let mut starts: Vec<Candidate<R::Laid>> = Vec::new();
    let rounds = settings.quick.descent_rounds;
    for (variant, mut genes, summary) in placed {
        genes.changed_edges.clear();
        summary.keep(&mut genes);
        let parts: Vec<String> = parts_owned(&summary).iter().map(|(name, value)| format!("{name} {value:.0}")).collect();
        log(&format!("quick placement {variant:?}: score {:.1} = {}", summary.score().total, parts.join(" + ")));
        let placed = Candidate {
            composition: genes.composition(),
            genes,
            score: summary.score().total,
            summary: Arc::new(summary),
            lineage: 0,
            depth: 0,
        };
        let start = placed.clone();
        let (layout, first) = quick_descent(context, placed, rounds, beam, threads, &mut evaluations, &mut known, log);
        // A start the placement alone — the rough score — finds no worse than its end: the descent left it by the
        // estimate of its routes alone.
        if settings.quick.laid_starts
            && crate::placement::proxy::rough_score(&prices, &start.genes) <= crate::placement::proxy::rough_score(&prices, &layout.genes) + ROUNDING
        {
            starts.push(start);
        }
        log(&format!("quick variant {variant:?}: score {:.1} after the descent", layout.score));
        descended.push(layout);
        runners.extend(first.into_iter().map(|runner| (variant, runner)));
    }
    let mut ends = Vec::new();
    for (variant, runner) in runners {
        let (start, from) = (runner.genes.operation.clone(), runner.score);
        let (layout, _) = quick_descent(context, runner, rounds.saturating_sub(1), 1, threads, &mut evaluations, &mut known, log);
        log(&format!("quick variant {variant:?} from its first step {start} {from:.1}: score {:.1} after the descent", layout.score));
        ends.push(layout);
    }
    (descended, ends, starts, evaluations)
}

/// The quick mode: the layouts of `quick_descended`; the cheapest of them goes through the passes that finish a
/// search's winner — refolds of frames, swaps of ports, band chains on one level. No search and no chance: the same
/// spec and settings give the same layout.
pub fn quick_layout<R: Routing>(context: &R, log: &mut dyn FnMut(&str)) -> SearchOutcome<R::Laid> {
    let settings = &context.settings();
    let started = Instant::now();
    let cpu_started = ProcessTime::now();
    let threads = thread_count(settings.search.threads);
    let (descended, runners, starts, mut evaluations) = quick_descended(context, settings.quick.first_beam.max(1), log);
    // The cheapest after the descent; the order of the variants settles a tie.
    let cheapest = |layouts: Vec<Candidate<R::Laid>>| {
        layouts.into_iter().reduce(|best, layout| if layout.score < best.score - ROUNDING { layout } else { best })
    };
    // Every end — the variants' own and the runners-up's, and the starts `quick.laid_starts` keeps —, each placement
    // once, goes through the passes that move nodes; the cheapest by the estimate is the best, the others the
    // candidates: the picture lays each afresh and the cheapest laying wins.
    let mut ends: Vec<Candidate<R::Laid>> = Vec::new();
    for end in descended.into_iter().chain(runners).chain(starts) {
        if !ends.iter().any(|other| placement_key(&other.genes) == placement_key(&end.genes)) {
            ends.push(end);
        }
    }
    let mut rejected = Rejected::new(settings.search.final_candidates);
    let finished: Vec<Candidate<R::Laid>> = ends.into_iter().map(|end| quick_finish(context, end, threads, &mut evaluations, log, &mut rejected)).collect();
    let winner = cheapest(finished.clone()).expect("the quick placement has a variant");
    let flow = flow_candidates(context, &winner.genes);
    let candidates = other_placements(&winner.genes, flow.into_iter().chain(finished.into_iter().map(|end| end.genes)).chain(rejected.placements()));
    SearchOutcome {
        best: winner,
        candidates,
        trace: SearchTrace::default(),
        stats: SearchStats {
            evaluations,
            generations: 0,
            milliseconds: started.elapsed().as_millis(),
            cpu_milliseconds: cpu_started.elapsed().as_millis(),
            threads,
            stopped_because: Some("quick".to_string()),
        },
    }
}

/// The passes that finish quick's layout, as they finish a search's winner: refolds of frames, the obvious moves of
/// compactness — the passes that move nodes; the routing is the picture's (`lay`).
fn quick_finish<R: Routing>(
    context: &R,
    winner: Candidate<R::Laid>,
    threads: usize,
    evaluations: &mut usize,
    log: &mut dyn FnMut(&str),
    rejected: &mut Rejected,
) -> Candidate<R::Laid> {
    let (settings, graph) = (&context.settings(), context.graph());
    let winner = if settings.quick.rough_finalists > 0 {
        let children = |genes: &Laying, _: &R::Laid| {
            rough_finalists(context, genes, crate::placement::mutations::refolds_of_every_frame(graph, genes), settings.quick.round_limit())
        };
        final_rounds(context, winner, settings.search.final_refold_cells, children, "refolds", settings.quick.rough_batch(), threads, evaluations, log, Some(&mut *rejected))
    } else {
        final_refolds(context, winner, threads, evaluations, log, rejected)
    };
    final_compactions(context, winner, threads, evaluations, log, rejected)
}

/// The targeted descent of the quick mode, `rounds` rounds (`quick.descent_rounds`): each takes the heaviest defects the
/// search would consider (`search.defects_considered`), answers each with every move of its row of the defect table,
/// and the cheapest child that beats the layout becomes the layout. A round with no better child ends the descent. A
/// layout the descents have evaluated before (`known`) is not evaluated again: it lost to a layout no worse than this
/// one. The moves draw on a random stream of a fixed seed: the same spec gives the same layout.
///
/// Beside the end, the next best children of the first round that beat the placement, cheapest first, up to
/// `beam − 1` of them: the starts the descent did not take.
#[allow(clippy::too_many_arguments)]
fn quick_descent<R: Routing>(
    context: &R,
    placed: Candidate<R::Laid>,
    rounds: usize,
    beam: usize,
    threads: usize,
    evaluations: &mut usize,
    known: &mut HashSet<u64>,
    log: &mut dyn FnMut(&str),
) -> (Candidate<R::Laid>, Vec<Candidate<R::Laid>>) {
    let graph = context.graph();
    let settings = &context.settings().search;
    let mut random = Random::new(settings.random_seed);
    // The stream of the other targets of `quick.every_target`: the draws of the moves keep their own stream.
    let mut every = Random::new(settings.random_seed.wrapping_add(1));
    known.insert(genes_key(&placed.genes));
    // The children of a round in the order they were made, each marked when it is the first child — the main move —
    // of one of the `quick.leading_defects` heaviest defects. With `quick.every_target` the other culprit nodes of
    // each defect follow them all: the round's own children stay as they were, the leading ones first.
    let quick = &context.settings().quick;
    let mut marked = |genes: &Laying, summary: &R::Laid| {
        let (considered, _) = crate::placement::defects::search_defects(graph, genes, &summary.score(), settings);
        let mut children = Vec::new();
        let mut moves = Vec::new();
        for (rank, defect) in considered.into_iter().enumerate() {
            let mut first = rank < quick.leading_defects;
            for (mutation, _, _) in crate::placement::defects::move_chances(graph, genes, defect, settings) {
                for mut child in apply_mutation(graph, genes, defect, mutation, &mut random, settings) {
                    crate::placement::mutations::drop_stale_avoided(graph, genes, &mut child);
                    if first_time(known, &mut child) {
                        children.push((child, std::mem::take(&mut first)));
                    }
                }
                moves.push((defect, mutation));
            }
        }
        if quick.every_target {
            for (defect, mutation) in moves {
                if !matches!(mutation, Mutation::MoveUnit(crate::placement::mutations::Pick::Culprit | crate::placement::mutations::Pick::End, _)) {
                    continue;
                }
                let made = crate::placement::mutations::apply_mutation_every_target(graph, genes, defect, mutation, &mut every, settings);
                for mut child in made {
                    crate::placement::mutations::drop_stale_avoided(graph, genes, &mut child);
                    if first_time(known, &mut child) {
                        children.push((child, false));
                    }
                }
            }
        }
        children
    };
    // In the order of the rough score the leading children come first, whatever their rough score: a defect of labels
    // or of routes is one the rough score does not see.
    let rough = |genes: &Laying, summary: &R::Laid| {
        let children = marked(genes, summary);
        if quick.rough_finalists == 0 {
            return children.into_iter().map(|(child, _)| child).collect();
        }
        let (leads, others): (Vec<(Laying, bool)>, Vec<(Laying, bool)>) = children.into_iter().partition(|(_, lead)| *lead);
        let others = rough_finalists(context, genes, others.into_iter().map(|(child, _)| child).collect(), quick.round_limit());
        leads.into_iter().map(|(child, _)| child).chain(others).collect()
    };
    let batch = quick.rough_batch();
    let (descended, runners) = final_rounds_kept(context, placed, rounds, rough, "descent", batch, beam, threads, evaluations, log, None, None);
    if quick.rough_finalists == 0 {
        return (descended, runners);
    }
    // The finish of a descent in the order of the rough score: rounds that score every child in full and take the
    // cheapest, while a round improves.
    // With `quick.full_cap` a full round scores at most that many children that move a node, the cheapest by the rough
    // score, and as many that keep the slots.
    let children = |genes: &Laying, summary: &R::Laid| {
        let children: Vec<Laying> = marked(genes, summary).into_iter().map(|(child, _)| child).collect();
        if quick.full_cap == 0 {
            return children;
        }
        rough_finalists(context, genes, children, quick.full_cap)
    };
    (final_rounds(context, descended, quick.full_rounds, children, "full descent", usize::MAX, threads, evaluations, log, None), runners)
}

/// The children in the order of the rough score (`proxy`): those that move a node, the lowest rough score first, the order of the children settling a tie; then those that keep the slots, as they came — the
/// rough score does not tell them from their parent. The rounds score them in full in batches of
/// `quick.rough_finalists` (`QuickSettings::rough_batch`), the first batch with a better child ending the round.
///
/// With a cap, at most that many of each: the cheapest that move a node, the first that keep the slots.
fn rough_finalists<R: Routing>(context: &R, parent: &Laying, children: Vec<Laying>, cap: usize) -> Vec<Laying> {
    let (moved, rerouted): (Vec<Laying>, Vec<Laying>) =
        children.into_iter().partition(|child| child.row != parent.row || child.column != parent.column);
    let threads = thread_count(context.settings().search.threads);
    let prices = crate::placement::proxy::Rough::new(context.graph(), context.sizes(), context.settings());
    let rough = map_in_parallel(&moved, threads, |child| crate::placement::proxy::rough_score(&prices, child));
    let mut ranked: Vec<(f64, Laying)> = rough.into_iter().zip(moved).collect();
    ranked.sort_by(|first, second| first.0.total_cmp(&second.0));
    ranked.into_iter().take(cap).map(|(_, child)| child).chain(rerouted.into_iter().take(cap)).collect()
}

/// Rounds of children on the winner after the search: the cheapest child below the winner's score becomes the winner,
/// and the next round starts from it. A round without a better child ends the pass. The children count among the
/// evaluations though the search's own limit is spent.
#[allow(clippy::too_many_arguments)]
fn final_rounds<R: Routing>(
    context: &R,
    winner: Candidate<R::Laid>,
    rounds: usize,
    children_of: impl FnMut(&Laying, &R::Laid) -> Vec<Laying>,
    name: &str,
    batch: usize,
    threads: usize,
    evaluations: &mut usize,
    log: &mut dyn FnMut(&str),
    rejected: Option<&mut Rejected>,
) -> Candidate<R::Laid> {
    final_rounds_kept(context, winner, rounds, children_of, name, batch, 1, threads, evaluations, log, rejected, None).0
}

/// A measure of a laying that a tie may lower: a child of a round as cheap as the winner, within `ROUNDING`, becomes
/// the winner when it lowers the measure — strictly, so the rounds never go round in a circle — and no child is
/// cheaper.
type TieMeasure<'a> = &'a dyn Fn(&Laying) -> usize;

/// `final_rounds`, and beside its end the next best children of its first round that beat the winner, as candidates,
/// cheapest first, up to `kept − 1` of them; the order of the children settles a tie, as it does for the best. They are
/// given only when the rounds end in a minimum — a round with no better child — before they are spent: rounds cut by
/// their number end where they do for want of rounds, not for the path they took.
#[allow(clippy::too_many_arguments)]
fn final_rounds_kept<R: Routing>(
    context: &R,
    mut winner: Candidate<R::Laid>,
    rounds: usize,
    mut children_of: impl FnMut(&Laying, &R::Laid) -> Vec<Laying>,
    name: &str,
    batch: usize,
    kept: usize,
    threads: usize,
    evaluations: &mut usize,
    log: &mut dyn FnMut(&str),
    mut rejected: Option<&mut Rejected>,
    ties: Option<TieMeasure>,
) -> (Candidate<R::Laid>, Vec<Candidate<R::Laid>>) {
    let (started, before) = (Instant::now(), *evaluations);
    let (mut runners, mut minimum) = (Vec::new(), false);
    'rounds: for round in 0..rounds {
        let children = children_of(&winner.genes, &winner.summary);
        if children.is_empty() {
            minimum = true;
            break;
        }
        // The children in batches, in their order: the first batch with a child that beats the winner gives the round's
        // best; a round whose batches have none ends the rounds.
        let mut best: Vec<(Laying, R::Laid)> = Vec::new();
        // With a tie measure: the child as cheap as the winner that lowers it most, the cheaper of two, then the first.
        let mut tied: Option<(usize, Laying, R::Laid)> = None;
        let measured = ties.map(|measure| measure(&winner.genes));
        for children in children.chunks(batch.max(1)) {
            // `GENETIC_ROUGH_PAIRS`: every child of a descent is scored in full, with no bound, and its rough score and its
            // score go to that file, one round after another — the study of the rough score. The children that win are the
            // same: a child the bound cuts off is worse than the winner.
            let pairs = std::env::var_os("GENETIC_ROUGH_PAIRS").filter(|_| name == "descent");
            let tasks: Vec<EvaluationTask<R::Laid>> = children
                .iter()
                .map(|genes| {
                    let mut genes = genes.clone();
                    genes.normalize();
                    // A tie must not be cut off by the bound: the limit stands a rounding above the winner's score.
                    let limit = if pairs.is_some() { f64::INFINITY } else if ties.is_some() { winner.score + ROUNDING } else { winner.score };
                    EvaluationTask { genes, parent: Some(winner.summary.clone()), limit }
                })
                .collect();
            let summaries = evaluate_in_parallel(context, &tasks, threads);
            *evaluations += tasks.len();
            if let Some(rejected) = rejected.as_deref_mut() {
                for (task, summary) in tasks.iter().zip(&summaries) {
                    let Some(summary) = summary else { continue };
                    if summary.score().total >= winner.score - ROUNDING {
                        rejected.offer(summary.score().total, &task.genes);
                    }
                }
            }
            if let Some(file) = &pairs {
                use std::io::Write;
                let mut out = std::fs::OpenOptions::new().create(true).append(true).open(file).expect("the pairs file opens");
                let parts = |parts: &[(&str, f64)]| {
                    parts.iter().map(|(name, value)| format!("{name}={value:.1}")).collect::<Vec<_>>().join(",")
                };
                let prices = crate::placement::proxy::Rough::new(context.graph(), context.sizes(), context.settings());
                let rough = |genes: &Laying| crate::placement::proxy::rough_parts(&prices, genes);
                writeln!(out, "parent - {} {}", parts(&rough(&winner.genes)), parts(&winner.summary.score().parts))
                    .expect("the pairs file is written");
                for (task, summary) in tasks.iter().zip(&summaries) {
                    let Some(summary) = summary else { continue };
                    let moved = task.genes.row != winner.genes.row || task.genes.column != winner.genes.column;
                    let kind = if moved { "moved" } else { "rerouted" };
                    writeln!(out, "{kind} {} {} {}", task.genes.operation.replace(' ', "_"), parts(&rough(&task.genes)), parts(&summary.score().parts))
                        .expect("the pairs file is written");
                }
            }
            // The better children, cheapest first; the sort is stable, so the first of equal ones leads.
            let (mut better, even): (Vec<(Laying, R::Laid)>, Vec<(Laying, R::Laid)>) = tasks
                .into_iter()
                .zip(summaries)
                .filter_map(|(task, summary)| Some((task.genes, summary?)))
                .filter(|(_, summary)| summary.score().total <= winner.score + ROUNDING)
                .partition(|(_, summary)| summary.score().total < winner.score - ROUNDING);
            if let (Some(measure), Some(now)) = (ties, measured) {
                for (genes, summary) in even {
                    let lowered = measure(&genes);
                    let ahead = |(was, _, kept): &(usize, Laying, R::Laid)| {
                        lowered < *was || (lowered == *was && summary.score().total < kept.score().total - ROUNDING)
                    };
                    if lowered < now && tied.as_ref().is_none_or(ahead) {
                        tied = Some((lowered, genes, summary));
                    }
                }
            }
            if !better.is_empty() {
                better.sort_by(|first, second| first.1.score().total.total_cmp(&second.1.score().total));
                best = better;
                break;
            }
        }
        if best.is_empty() {
            best.extend(tied.map(|(_, genes, summary)| (genes, summary)));
        }
        let mut best = best.into_iter();
        let Some((genes, summary)) = best.next() else {
            minimum = true;
            break 'rounds;
        };
        if round == 0 {
            runners = best.take(kept.saturating_sub(1)).map(|(genes, summary)| promoted(&winner, genes, summary)).collect();
        }
        log(&format!("after the search: {} {:.1} → {:.1}", genes.operation, winner.score, summary.score().total));
        winner = promoted(&winner, genes, summary);
    }
    if *evaluations > before {
        log(&format!("{name} after the search: {} evaluations, {} ms", *evaluations - before, started.elapsed().as_millis()));
    }
    if !minimum {
        runners.clear();
    }
    (winner, runners)
}

/// A child of a final round as the candidate that takes its parent's place: the routing choices its evaluation made
/// become its genes.
fn promoted<L: Routes>(parent: &Candidate<L>, mut genes: Laying, summary: L) -> Candidate<L> {
    genes.changed_edges.clear();
    summary.keep(&mut genes);
    Candidate {
        composition: genes.composition(),
        genes,
        score: summary.score().total,
        summary: Arc::new(summary),
        lineage: parent.lineage,
        depth: parent.depth + 1,
    }
}

/// `search.final_refold_cells`: rounds of `refold` on the winner. Every new shape of the content of every frame gives
/// a child; the cheapest child below the winner's score becomes the winner, and the next round starts from it. A round
/// without a better child ends the pass. The search itself does not cross to such a shape: one step at a time — a row
/// more before the column it frees is gone — every layout on the way is dearer.
fn final_refolds<R: Routing>(
    context: &R,
    winner: Candidate<R::Laid>,
    threads: usize,
    evaluations: &mut usize,
    log: &mut dyn FnMut(&str),
    rejected: &mut Rejected,
) -> Candidate<R::Laid> {
    // A refold child is normalised already: `final_rounds` normalising it again changes nothing.
    let children = |genes: &Laying, _: &R::Laid| crate::placement::mutations::refolds_of_every_frame(context.graph(), genes);
    let rounds = context.settings().search.final_refold_cells;
    final_rounds(context, winner, rounds, children, "refolds", usize::MAX, threads, evaluations, log, Some(rejected))
}

/// `search.final_flow_moves`: the obvious moves of the flow on the winner (`mutations::flow_children`), at most this
/// many, as candidates of the picture: it lays each afresh, and the cheapest laying wins. The search's evaluation
/// misjudges exactly these moves, so they are not judged by it.
fn flow_candidates<R: Routing>(context: &R, winner: &Laying) -> Vec<Laying> {
    let settings = &context.settings().search;
    if settings.final_flow_moves == 0 {
        return Vec::new();
    }
    let mut children = crate::placement::mutations::flow_children(context.graph(), winner, settings);
    children.truncate(settings.final_flow_moves);
    children
}

/// `search.final_compactions`: rounds of the obvious moves of compactness on the winner
/// (`mutations::compaction_children`) — a lone node off a sparse outer line, an empty line shut, a node slid into a
/// gap. The cheapest child below the winner's score becomes the winner and the next round starts from it; a round
/// without a better child ends the pass. With `search.compaction_tie_shrinks`, a child as cheap as the winner that
/// shrinks the picture's extent (`live_lines`) is taken when none is cheaper: a hanging node packs into a free place
/// when the score is otherwise equal.
fn final_compactions<R: Routing>(
    context: &R,
    winner: Candidate<R::Laid>,
    threads: usize,
    evaluations: &mut usize,
    log: &mut dyn FnMut(&str),
    rejected: &mut Rejected,
) -> Candidate<R::Laid> {
    let settings = &context.settings().search;
    let children = |genes: &Laying, _: &R::Laid| crate::placement::mutations::compaction_children(context.graph(), genes, settings);
    let measure = |genes: &Laying| live_lines(context.graph(), context.sizes(), genes);
    let ties: Option<TieMeasure> = settings.compaction_tie_shrinks.then_some(&measure);
    final_rounds_kept(context, winner, settings.final_compactions, children, "compactions", usize::MAX, 1, threads, evaluations, log, Some(rejected), ties).0
}

/// The extent of a placement as it is drawn, in lines: the rows that hold a node's box — the row a node starts in, and
/// each further row of a tall node's span its box reaches into — and the columns that hold a node. A row only a tall
/// node's span covers, its box ending above it, keeps the room under that node and takes no height once drawn: it is
/// no line of the extent: a lone node below tall ones that leaves it makes the picture a row lower.
fn live_lines(graph: &crate::graph::DiagramGraph, sizes: &crate::sizes::RailSizes, genes: &Laying) -> usize {
    let pitch = sizes.node_height + sizes.row_gap;
    let mut rows = std::collections::BTreeSet::new();
    let mut columns = std::collections::BTreeSet::new();
    for node in 0..graph.real_nodes {
        let (row, column) = (genes.row[node], genes.column[node]);
        columns.insert(column);
        rows.extend((0..graph.span_of(node)).filter(|&step| step == 0 || sizes.box_height_of(node) > step * pitch).map(|step| row + step));
    }
    rows.len() + columns.len()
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
/// the best chain_beam layouts, worse ones included. The best layout met on the way joins the lineage if it beats the
/// start.
struct Chain<L> {
    start_score: f64,
    start_penalties: HashMap<String, f64>,
    beam: Vec<Candidate<L>>,
    /// The best layout met on the way that beats the start.
    found: Option<Candidate<L>>,
    /// A step gave no child: the chain is over.
    ended: bool,
}

impl<L: Routes> Chain<L> {
    fn new(start: &Candidate<L>) -> Chain<L> {
        Chain {
            start_score: start.score,
            start_penalties: start
                .summary
                .score()
                .defects
                .iter()
                .map(|defect| (defect_key(defect), defect.penalty))
                .collect(),
            beam: vec![start.clone()],
            found: None,
            ended: false,
        }
    }

    /// The children of the step at `depth`, each with its parent of the beam: the moves for one defect of every layout
    /// of the beam. Empty — the chain is over.
    fn step<R: Routing<Laid = L>>(
        &self,
        context: &R,
        depth: usize,
        random: &mut Random,
        compacted: &mut Compacted,
    ) -> Vec<(Laying, &Candidate<L>)> {
        let graph = context.graph();
        let settings = &context.settings().search;
        let mut items: Vec<(Laying, &Candidate<L>)> = Vec::new();
        for state in &self.beam {
            let defects = &state.summary.score().defects;
            if defects.is_empty() {
                continue;
            }
            let worsened = (depth > 0)
                .then(|| {
                    defects
                        .iter()
                        .map(|defect| {
                            let before = self.start_penalties.get(&defect_key(defect)).copied().unwrap_or(0.0);
                            (defect, defect.penalty - before)
                        })
                        .filter(|(_, growth)| *growth > ROUNDING)
                        .max_by(|first, second| first.1.total_cmp(&second.1))
                        .map(|(defect, _)| defect)
                })
                .flatten();
            let defect = match worsened {
                Some(defect) => defect,
                None => {
                    let (considered, weights) =
                        crate::placement::defects::search_defects(graph, &state.genes, &state.summary.score(), settings);
                    if considered.is_empty() {
                        continue;
                    }
                    considered[random.weighted_index(&weights)]
                }
            };
            for mut genes in defect_children(graph, &state.genes, defect, random, settings, compacted) {
                genes.cause = format!("chain {}", depth + 1);
                crate::placement::mutations::drop_stale_avoided(graph, &state.genes, &mut genes);
                items.push((genes, state));
            }
        }
        items
    }

    /// The evaluated children of a step: the best `beam` distinct ones become the beam, and the best of them is found
    /// when it beats the best met so far. False — no child: the chain is over.
    fn take(&mut self, mut children: Vec<Candidate<L>>, beam: usize) -> bool {
        children.sort_by(by_score);
        let children: Vec<Candidate<L>> = distinct(children).into_iter().take(beam).collect();
        if children.is_empty() {
            return false;
        }
        let bar = self.found.as_ref().map_or(self.start_score, |candidate| candidate.score);
        if children[0].score < bar - ROUNDING {
            self.found = Some(children[0].clone());
        }
        self.beam = children;
        true
    }
}

/// Children of one parent: directed moves for its defects, then the random moves with their chances.
fn offspring<R: Routing>(
    context: &R,
    parent: &Candidate<R::Laid>,
    random: &mut Random,
    compacted: &mut Compacted,
) -> Vec<Laying> {
    let graph = context.graph();
    let settings = &context.settings().search;
    let (defects, weights) =
        crate::placement::defects::search_defects(graph, &parent.genes, &parent.summary.score(), settings);
    let mut made = Vec::new();
    let add = |genes: Vec<Laying>, cause: &str, made: &mut Vec<Laying>| {
        for mut child in genes {
            child.cause = cause.to_string();
            crate::placement::mutations::drop_stale_avoided(graph, &parent.genes, &mut child);
            made.push(child);
        }
    };
    if !defects.is_empty() {
        for _ in 0..settings.defects_per_parent {
            let defect = defects[random.weighted_index(&weights)];
            let children = defect_children(
                graph,
                &parent.genes,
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
    let pairs = crate::placement::mutations::sibling_containers(graph);
    if settings.random_swap_containers_chance > 0.0
        && !pairs.is_empty()
        && random.chance(settings.random_swap_containers_chance)
    {
        let (first, second) = *random.pick(&pairs);
        if let Some(child) = swap_containers(graph, &parent.genes, first, second) {
            add(vec![child], "random_swap_containers", &mut made);
        }
    }
    // Change of an auto flow's kind. A diagram without such flows does not roll the chance: its search does not change.
    if graph
            .flows
            .iter()
            .any(|flow| flow.kind == crate::flows::FlowKind::Auto)
        && random.chance(settings.random_flow_kind_chance)
        && let Some(child) = crate::placement::mutations::change_flow_kind(graph, &parent.genes, random)
    {
        add(vec![child], "random_flow_kind", &mut made);
    }
    // The random call of the compaction: the outermost line of a random side goes inward — the `outer` scope. A zero
    // chance draws no random number: the search does not change.
    if settings.random_compact_chance > 0.0 && random.chance(settings.random_compact_chance) {
        let side = random.below(crate::slots::SIDES);
        // The units move towards the side opposite the pushed one; relations near the moved nodes are routed anew.
        let pushes = crate::placement::mutations::compact_variants(
            graph,
            &parent.genes,
            crate::placement::mutations::CompactScope::Outer,
            crate::slots::OPPOSITE_SIDE[side],
            settings.compact_chain_depth,
            true,
        );
        for mut child in pushes {
            child.cause = "random_compact".to_string();
            made.push(child);
        }
    }
    if random.chance(settings.random_move_chance) {
        let node = random.below(graph.nodes.len());
        let defect = Defect::new(DefectKind::Any, 1.0, vec![node], Vec::new());
        let children = mutations_for_defect(
            graph,
            &parent.genes,
            &defect,
            random,
            settings,
        );
        add(children, "random_move", &mut made);
    }
    made
}

fn run<R: Routing>(routing: &R, task: &EvaluationTask<R::Laid>) -> Option<R::Laid> {
    routing.estimate(&task.genes, task.parent.as_deref(), task.limit)
}

/// Evaluates the tasks; result i is the evaluation of task i, None means the task was cut off by the bound.
fn evaluate_in_parallel<R: Routing>(
    routing: &R,
    tasks: &[EvaluationTask<R::Laid>],
    threads: usize,
) -> Vec<Option<R::Laid>> {
    map_in_parallel(tasks, threads, |task| run(routing, task))
}

/// `evaluate_in_parallel` with the thread time of every task in seconds, measured with `GENETIC_STATS` only, else 0.
/// The threads take the tasks the dearest first by `predicted_cost`, so that a batch does not wait at its end on a dear
/// task started last; the results come back in the order of the tasks, the same in any order of work.
fn evaluate_timed<R: Routing>(routing: &R, tasks: &[EvaluationTask<R::Laid>], threads: usize) -> Vec<(Option<R::Laid>, f64)> {
    let metered = crate::stats::enabled();
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(predicted_cost(&tasks[index])));
    let done = map_in_parallel(&order, threads, |&index| {
        let started = metered.then(cpu_time::ThreadTime::now);
        let summary = run(routing, &tasks[index]);
        (summary, started.map_or(0.0, |started| started.elapsed().as_secs_f64()))
    });
    let mut results: Vec<Option<(Option<R::Laid>, f64)>> = (0..tasks.len()).map(|_| None).collect();
    for (index, result) in order.into_iter().zip(done) {
        results[index] = Some(result);
    }
    results.into_iter().map(|result| result.expect("every task is done")).collect()
}

/// The work of a task foreseen before it: the relations it routes anew. A child that moved nodes routes the relations
/// of the moved nodes, one that only reroutes a few.
fn predicted_cost<L: Routes>(task: &EvaluationTask<L>) -> usize {
    task.genes.changed_edges.len()
}
