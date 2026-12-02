//! What a developer of the engine runs and an author never does.
//!
//! `genetic try`: one move applied to a ready layout, no search — a move by name with its targets, nodes put into
//! slots, or the search's own choice on the layout's defects. The child keeps the layout's routes of untouched
//! relations; its picture carries its layout. For debugging moves: compare its score with the layout's.
//!
//! `genetic bench`: the search over specs and seeds — score, evaluations, generations, wall-clock and CPU time.
//! Quality is compared at an equal number of evaluations: the result does not depend on machine load. Specs and seeds
//! run one after another: parallel runs share cores and distort timings.
//!
//! The trace: the report of a search written with `draw --trace <folder>` — HTML with a score chart by generation,
//! lineages, mutations and an improvement feed with a snapshot of each new best layout.

use crate::drawing::compaction::compact_layout;
use crate::routing::evaluation::{EvaluationContext, EvaluationSummary, evaluate};
use crate::placement::evolution::{GenerationRecord, LineageRecord, SearchOutcome};
use crate::commands::files::{LAYOUT_FORMAT_VERSION, LayoutFile, ScoreRecord, layout_line, read_layout};
use crate::picture::GeometryFile;
use crate::genes::Laying;
use crate::commands::pipeline::build_geometry;
use crate::graph::DiagramGraph;
use crate::commands::pipeline::{OutputNames, draw, layout_record, prepared};
use crate::project::IconFolder;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::spec::LoadedSpec;
use crate::drawing::svg::{escape, render_svg};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// A move for `try`: put nodes into slots, a search move by name with its targets, or the search's own choice — the
/// layout's defects and the moves that fit them. `Op` may keep only variants whose operation name is the given text
/// or starts with it and a space: one branch of the move.
pub enum TryMove {
    /// Nodes into slots; with `true` every relation is routed anew, not only those of the moved nodes.
    Put(Vec<(String, i32, i32)>, bool),
    Op(String, Vec<String>, Option<String>),
    /// The search's own choice; with a name `<row>|<move>` — the best child of that move for the heaviest defect of
    /// that table row, not the best child of all.
    Defects(Option<String>),
}

/// Search moves by name: `try --op` runs one of them on a layout.
pub const TRY_OPS: [&str; 9] = ["move-unit", "swap-containers", "flow-kind", "reroute", "place-fan", "compact", "refold", "compaction", "flow"];

/// Units of `--op move-unit`, given as its first target; the node, fan or container follows as the second.
pub const TRY_UNITS: [&str; 4] = ["node", "fan", "container", "group"];

/// Restrictions of `--op reroute`, given as its first target; the relation, fan or node follows as the second.
pub const TRY_REROUTES: [&str; 9] = ["edges", "near", "sides", "other-port", "swap-ports", "chain-ports", "fan-side", "rails+", "rails-"];

#[derive(Debug, Serialize)]
pub struct BenchRow {
    pub diagram: String,
    pub seed: u32,
    pub score: f64,
    pub evaluations: usize,
    pub generations: usize,
    pub seconds: f64,
    pub cpu_seconds: f64,
    pub threads: usize,
    pub stopped_because: Option<String>,
    /// Unrouted relations and crossings of the best layout.
    pub unrouted: usize,
    pub crossings: usize,
    /// The `fanLabelLeaf` term of the best layout: the score without it compares with runs made before the term.
    pub fan_label_off_trunk: f64,
    /// With `GENETIC_STATS`: the meter of the search's speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<BenchStats>,
}

/// The meter of a search: the passes of its evaluations and the CPU time of their phases, its children by what was
/// evaluated before, every best improvement, and the winner's slots, to match it against a layout by composition.
#[derive(Debug, Serialize)]
pub struct BenchStats {
    pub evaluations: crate::stats::PassStats,
    pub children: crate::placement::evolution::RepeatCounts,
    /// The children by what a memory of known compositions would say of them.
    pub known: BTreeMap<String, crate::placement::evolution::KnownTally>,
    pub improvements: Vec<BenchImprovement>,
    /// Row and column of every node by its id.
    pub slots: BTreeMap<String, (i32, i32)>,
    /// Every generation: its evaluations and time, the lineages alive, the best score, the diversity of the lineages,
    /// those born of a quick layout and whether the best is one of them.
    pub generations: Vec<BenchGeneration>,
    /// The operation of the initial layout the winner descends from.
    pub winner_origin: String,
}

#[derive(Debug, Serialize)]
pub struct BenchGeneration {
    pub generation: usize,
    pub evaluations: usize,
    pub milliseconds: u128,
    pub lineages: usize,
    pub best: f64,
    pub diversity: f64,
    pub quick_lineages: usize,
    pub best_from_quick: bool,
}

/// A best improvement of the search: the generation, the evaluations done when it was found, its score, the move that
/// gave it and its slots.
#[derive(Debug, Serialize)]
pub struct BenchImprovement {
    pub generation: usize,
    pub evaluations: usize,
    pub milliseconds: u128,
    pub score: f64,
    /// The operation that gave it, and the row and column of every node by its id.
    pub operation: String,
    pub slots: BTreeMap<String, (i32, i32)>,
}

/// One move applied to a ready layout, no search: the child keeps the layout's routes of untouched relations.
/// Writes the child's picture, which carries the child's layout with its routes. For debugging moves: compare its score
/// with the layout's.
pub fn run_try(
    spec_file: &Path,
    layout_file: Option<&Path>,
    split: &[String],
    moves: &TryMove,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
) -> Result<(GeometryFile, crate::score::Score, String), String> {
    let (loaded, graph, sizes) = prepared(spec_file, settings)?;
    icons.check_pictures(&loaded.spec)?;
    let mut layout: LayoutFile = match layout_file {
        Some(file) => read_layout(file)?,
        None => {
            let mut genes = crate::placement::seeding::initial_placement(&graph, settings.search.random_seed, &settings.placement);
            genes.split_fans.clear();
            genes.loose_fans.clear();
            LayoutFile {
                format_version: LAYOUT_FORMAT_VERSION,
                engine_version: env!("CARGO_PKG_VERSION").to_string(),
                spec_hash: loaded.layout_hash.clone(),
                structure_hash: None,
                random_seed: settings.search.random_seed,
                score: ScoreRecord { total: 0.0, parts: Default::default() },
                stats: None,
                genes,
                ids: None,
            }
        }
    };
    graph.restore_covered(&mut layout.genes);
    for id in split {
        let fan = graph.fans.iter().position(|fan| &fan.id == id).ok_or_else(|| format!("no fan {id}"))?;
        if !layout.genes.split_fans.contains(&fan) {
            layout.genes.split_fans.push(fan);
            layout.genes.loose_fans.retain(|&other| other != fan);
        }
    }
    let context = EvaluationContext::new(&graph, &sizes, settings);
    // The parent with its own routes: they are what the child inherits. The placement is evaluated first, and the
    // laying takes the relations that routing split at their source, the shapes of its fan trees and its rails.
    let mut genes = Laying::from(layout.genes.clone());
    let parent = evaluate(&context, &genes, None).summary();
    genes.split_at_source.clone_from(&parent.split_at_source);
    genes.fan_hub_sides.clone_from(&parent.fan_hub_sides);
    genes.extra_column_rails.clone_from(&parent.extra_column_rails);
    genes.extra_row_rails.clone_from(&parent.extra_row_rails);
    // The parent's score and the child's picture are their placements laid afresh, as every picture is
    // (`lay::lay`); the move is chosen by the search's evaluation with the parent's routes.
    let (_, parent_laid) = crate::routing::lay::lay(&context, &genes);
    eprintln!("  parent score {:.1}", parent_laid.score.total);
    let chosen = apply_try_move(&graph, &context, settings, &genes, &parent, moves)?;
    let operation = chosen.operation.clone();
    let (mut child, summary) = crate::routing::lay::lay(&context, &chosen);
    child.operation = operation.clone();
    let record = layout_line(&layout_record(&graph, &loaded.layout_hash, settings.search.random_seed, &child, &summary))?;
    // The picture is drawn from the laid routes: nothing is routed anew.
    let mut drawn = child.child();
    drawn.operation = child.operation.clone();
    let (geometry, score) = draw(
        &loaded,
        &graph,
        &sizes,
        settings,
        &drawn,
        outputs,
        icons,
        Some(&summary),
        record,
    )?;
    Ok((geometry, score, operation))
}

/// One move of `try` on genes: the best of its variants by score with the parent's routes.
pub fn apply_try_move(
    graph: &DiagramGraph,
    context: &EvaluationContext,
    settings: &Settings,
    genes: &Laying,
    parent: &EvaluationSummary,
    moves: &TryMove,
) -> Result<Laying, String> {
    Ok(match moves {
        TryMove::Op(op, targets, variant) => {
            let variants = op_variants(graph, genes, parent, op, targets, settings)?;
            best_variant(context, genes, parent, variants, variant.as_deref())
                .map_err(|error| format!("{op}: {error}"))?
        }
        TryMove::Defects(only) => {
            // The parent's defects come from its own evaluation with its routes.
            let mut own = genes.child();
            own.operation = "parent".to_string();
            let summary = evaluate(context, &own, Some(parent)).summary();
            defect_choice(graph, context, settings, genes, &summary, only.as_deref())?
        }
        TryMove::Put(slots, fresh) => {
            let mut child = genes.child();
            let mut moved = Vec::new();
            for (id, row, column) in slots {
                let node = graph
                    .nodes
                    .iter()
                    .position(|node| &node.id == id)
                    .ok_or_else(|| format!("no node {id}"))?;
                child.row[node] = *row;
                child.column[node] = *column;
                moved.push(node);
            }
            // A tall node takes the slots it covers along.
            graph.restore_covered(&mut child);
            child.normalize();
            child.changed_edges = if *fresh { (0..graph.edges.len()).collect() } else { graph.edges_touching(&moved) };
            // The hub side of a fan tree was chosen for the old slots: a fan whose relations are routed anew chooses
            // again.
            let changed = child.changed_edges.clone();
            child.fan_hub_sides.retain(|&fan, _| !graph.fans[fan].edges.iter().any(|edge| changed.contains(edge)));
            child.operation = format!("put {}", slots.iter().map(|(id, row, column)| format!("{id}→{row},{column}")).collect::<Vec<_>>().join(" "));
            // The kind of an `auto` flow is a gene: when the given slots break the order under the kind the layout
            // has, the flow takes the first kind the slots fit.
            for flow in 0..graph.flows.len() {
                if crate::placement::seeding::placement_is_valid(graph, &child) {
                    break;
                }
                if graph.flows[flow].kind != crate::flows::FlowKind::Auto || child.flow_kinds.len() != graph.flows.len() {
                    continue;
                }
                let kept = child.flow_kinds[flow];
                let fits = crate::flows::CONCRETE_KINDS.iter().copied().find(|&kind| {
                    child.flow_kinds[flow] = kind;
                    crate::placement::seeding::placement_is_valid(graph, &child)
                });
                child.flow_kinds[flow] = fits.unwrap_or(kept);
            }
            if !crate::placement::seeding::placement_is_valid(graph, &child) {
                return Err("the slots are not a valid placement".to_string());
            }
            child
        }
    })
}

/// Every spec with its settings — those `draw` loads for it — on every seed, searched as `draw` searches.
pub fn run_bench(specs: &[(&Path, Settings)], seeds: &[u32]) -> Result<Vec<BenchRow>, String> {
    let mut rows = Vec::new();
    println!(
        "{:<28} {:>6} {:>9} {:>11} {:>9} {:>9} {:>10} {:>12} {:>11}",
        "diagram",
        "seed",
        "score",
        "evaluations",
        "generations",
        "time, s",
        "cpu",
        "unrouted",
        "crossings"
    );
    for (file, settings) in specs {
        let (_, graph, sizes) = prepared(file, settings)?;
        let diagram = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("?")
            .to_string();
        for &seed in seeds {
            let mut seeded = settings.clone();
            seeded.search.random_seed = seed;
            let metered = crate::stats::enabled();
            if metered {
                crate::stats::take_passes();
                crate::routing::hubs::take_tree_shape_measures();
            }
            let outcome = crate::commands::pipeline::search(&graph, &sizes, &seeded, None, &mut |_| {});
            let score = &outcome.best.summary.score;
            let unrouted_penalty = score.part(crate::score::Term::Unrouted);
            let stats = metered.then(|| BenchStats {
                evaluations: crate::stats::take_passes(),
                children: outcome.trace.repeats.as_ref().map(|repeats| repeats.counts.clone()).unwrap_or_default(),
                known: outcome.trace.repeats.as_ref().map(|repeats| repeats.known.clone()).unwrap_or_default(),
                improvements: outcome
                    .trace
                    .improvements
                    .iter()
                    .map(|record| BenchImprovement {
                        generation: record.generation,
                        evaluations: record.evaluations,
                        milliseconds: record.milliseconds,
                        score: record.score,
                        operation: record.operation.clone(),
                        slots: (0..graph.real_nodes)
                            .map(|node| (graph.nodes[node].id.clone(), (record.genes.row[node], record.genes.column[node])))
                            .collect(),
                    })
                    .collect(),
                slots: (0..graph.real_nodes)
                    .map(|node| (graph.nodes[node].id.clone(), (outcome.best.genes.row[node], outcome.best.genes.column[node])))
                    .collect(),
                generations: outcome
                    .trace
                    .generations
                    .iter()
                    .map(|record| BenchGeneration {
                        generation: record.generation,
                        evaluations: record.evaluations,
                        milliseconds: record.milliseconds,
                        lineages: record.lineages,
                        best: record.best,
                        diversity: record.diversity,
                        quick_lineages: record.quick_lineages,
                        best_from_quick: record.best_from_quick,
                    })
                    .collect(),
                winner_origin: outcome
                    .trace
                    .lineages
                    .get(&outcome.best.lineage)
                    .map_or_else(String::new, |record| record.origin.clone()),
            });
            let row = BenchRow {
                diagram: diagram.clone(),
                seed,
                score: outcome.best.score,
                evaluations: outcome.stats.evaluations,
                generations: outcome.stats.generations,
                seconds: outcome.stats.milliseconds as f64 / 1000.0,
                cpu_seconds: outcome.stats.cpu_milliseconds as f64 / 1000.0,
                threads: outcome.stats.threads,
                stopped_because: outcome.stats.stopped_because.clone(),
                unrouted: (unrouted_penalty / settings.score.costs.unrouted).round() as usize,
                crossings: score.crossings,
                fan_label_off_trunk: score.part(crate::score::Term::FanLabelLeaf),
                stats,
            };
            println!(
                "{:<28} {:>6} {:>9.0} {:>11} {:>9} {:>9.1} {:>10.1} {:>12} {:>11}",
                row.diagram,
                row.seed,
                row.score,
                row.evaluations,
                row.generations,
                row.seconds,
                row.cpu_seconds,
                row.unrouted,
                row.crossings
            );
            if crate::stats::enabled() {
                println!(
                    "    moves: {}",
                    serde_json::json!({"operations": outcome.trace.operations, "causes": outcome.trace.causes, "picks": outcome.trace.picks})
                );
                for improvement in &outcome.trace.improvements {
                    println!(
                        "    best: gen {} score {:.1} lineage {} depth {} move {} | cause {} | picked {}",
                        improvement.generation,
                        improvement.score,
                        improvement.lineage,
                        improvement.depth,
                        improvement.operation,
                        improvement.cause,
                        improvement.genes.picked
                    );
                }
                println!("    path:{}", outcome.best.genes.path);
                println!("    tree shapes: {}", serde_json::json!(crate::routing::hubs::take_tree_shape_measures()));
                println!("    schedule: {}", serde_json::json!(crate::parallel::schedule::take()));
                let [children, same, kept, inherited, changed] = crate::stats::take();
                println!(
                    "    stats: children {children}, same slot layout {same} ({:.0}%), relations kept {kept}, laid on the parent's path {inherited} ({:.0}%), rerouted by the move {changed}",
                    100.0 * same as f64 / children.max(1) as f64,
                    100.0 * inherited as f64 / kept.max(1) as f64
                );
                let [valid, repaired, invalid] = crate::stats::take_built();
                let built = (valid + repaired + invalid).max(1) as f64;
                println!(
                    "    built: valid {valid}, repaired {repaired} ({:.1}%), invalid {invalid} ({:.1}%)",
                    100.0 * repaired as f64 / built,
                    100.0 * invalid as f64 / built
                );
                if let Some(stats) = &row.stats {
                    println!("    meter: {}", serde_json::json!({"evaluations": stats.evaluations, "children": stats.children, "known": stats.known}));
                }
            }
            rows.push(row);
        }
    }
    Ok(rows)
}

pub fn write_trace_report(
    folder: &Path,
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    outcome: &SearchOutcome<crate::routing::evaluation::EvaluationSummary>,
    icons: &IconFolder,
) -> Result<(), String> {
    let steps_folder = folder.join("steps");
    std::fs::create_dir_all(&steps_folder)
        .map_err(|error| format!("{}: {error}", steps_folder.display()))?;
    let context = EvaluationContext::new(graph, sizes, settings);
    let trace = &outcome.trace;
    // Snapshot of each improvement: geometry and SVG from the genes.
    for (index, improvement) in trace.improvements.iter().enumerate() {
        let evaluation = evaluate(&context, &improvement.genes, None);
        let compacted = compact_layout(
            graph,
            &improvement.genes,
            &evaluation,
            sizes,
            &settings.compaction,
        );
        let mut geometry = build_geometry(
            &loaded.spec,
            &loaded.spec_hash,
            graph,
            &compacted,
            sizes,
            &settings.render,
            &settings.tags,
            true,
        )?;
        geometry.title = format!(
            "{} — step {index}, score {}",
            loaded.spec.title,
            improvement.score.round()
        );
        let file = steps_folder.join(format!("{index:03}.svg"));
        std::fs::write(&file, render_svg(&geometry, icons, &settings.render, &settings.sequence))
            .map_err(|error| format!("{}: {error}", file.display()))?;
    }
    let search = &settings.search;
    let stats = &outcome.stats;
    let mut operations: Vec<(&String, &crate::placement::evolution::OperationStats)> =
        trace.operations.iter().collect();
    operations.sort_by(|first, second| {
        second
            .1
            .new_best
            .cmp(&first.1.new_best)
            .then(second.1.tried.cmp(&first.1.tried))
    });
    let killed = trace
        .lineages
        .values()
        .filter(|lineage| lineage.died_generation.is_some())
        .count();
    let average_children = if trace.generations.is_empty() {
        0.0
    } else {
        trace
            .generations
            .iter()
            .map(|record| record.children as f64)
            .sum::<f64>()
            / trace.generations.len() as f64
    };
    let winner = outcome.best.lineage;
    let mut lineage_rows: Vec<&LineageRecord> = trace.lineages.values().collect();
    lineage_rows.sort_by(|first, second| {
        first
            .history
            .last()
            .map_or(0.0, |entry| entry.1)
            .total_cmp(&second.history.last().map_or(0.0, |entry| entry.1))
    });
    let mut html = String::new();
    let _ = write!(
        html,
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Layout evolution</title>
<style>
:root {{ --bg: #fbfbfa; --fg: #1d1d1b; --muted: #6b6b66; --line: #deded9; --best: #2f6fd6; --median: #b8b8b0; --good: #1f7a3d; --bad: #b3261e; --card: #ffffff; }}
@media (prefers-color-scheme: dark) {{ :root:not([data-theme="light"]) {{ --bg: #161615; --fg: #ececea; --muted: #9a9a94; --line: #34342f; --best: #7aa7ff; --median: #5c5c56; --good: #6fcf8e; --bad: #ff8a80; --card: #1f1f1d; }} }}
body {{ margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.5 system-ui, sans-serif; }}
main {{ max-width: 1100px; margin: 0 auto; padding: 24px 16px 64px; }}
h1 {{ font-size: 22px; margin: 0 0 4px; }} h2 {{ font-size: 17px; margin: 32px 0 8px; }}
.muted, small {{ color: var(--muted); }}
.facts {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(160px, 1fr)); gap: 8px; margin: 16px 0; }}
.facts div {{ background: var(--card); border: 1px solid var(--line); border-radius: 8px; padding: 8px 12px; }}
.facts b {{ display: block; font-size: 20px; }}
.chart {{ width: 100%; height: auto; background: var(--card); border: 1px solid var(--line); border-radius: 8px; }}
.chart text {{ fill: var(--muted); font-size: 11px; }} .chart .grid {{ stroke: var(--line); }}
.chart polyline {{ fill: none; stroke-width: 2; }} .chart .best {{ stroke: var(--best); }} .chart .median {{ stroke: var(--median); stroke-dasharray: 5 3; }}
.chart .trails polyline {{ stroke-width: 1; opacity: .5; }} .chart .trails .alive {{ stroke: var(--good); }} .chart .trails .dead {{ stroke: var(--bad); }}
.legend span {{ margin-right: 16px; }} .legend i {{ display: inline-block; width: 14px; height: 3px; vertical-align: middle; margin-right: 6px; }}
table {{ border-collapse: collapse; width: 100%; background: var(--card); }} th, td {{ border-bottom: 1px solid var(--line); padding: 6px 8px; text-align: left; }} td.n {{ text-align: right; font-variant-numeric: tabular-nums; }}
.step {{ background: var(--card); border: 1px solid var(--line); border-radius: 8px; padding: 12px; margin: 12px 0; }}
.step header {{ display: flex; flex-wrap: wrap; gap: 8px; justify-content: space-between; }} .step p {{ margin: 6px 0; }}
.step img, img.final {{ width: 100%; height: auto; border: 1px solid var(--line); border-radius: 8px; margin-top: 8px; background: #fff; }}
.delta span {{ margin-right: 10px; font-variant-numeric: tabular-nums; }} .good {{ color: var(--good); }} .bad {{ color: var(--bad); }}
code {{ font-size: 13px; }} tr.win td {{ font-weight: 600; }} .table-wrap {{ overflow-x: auto; }}
</style></head><body><main>
<h1>Layout evolution: {title}</h1>
<p class="muted">Genetic search without crossover, by lineages. A lineage is a composition made of an initial layout and its descendants; there are up to {lineages} lineages at the start. Each generation produces about {children} children split evenly between lineages; a lineage keeps its {members} best members. After a grace period of {grace} generations a lineage dies if over {window} generations it improved by less than {share:.0}% and is not among the {leaders} leaders.</p>
<section class="facts">
  <div>Final score<b>{final_score}</b></div>
  <div>Initial score<b>{first_score}</b></div>
  <div>Generations<b>{generations}</b></div>
  <div>Evaluations<b>{evaluations}</b></div>
  <div>Children per generation<b>{average_children:.1}</b></div>
  <div>Time<b>{seconds:.1} s</b></div>
  <div>CPU<b>{cpu_seconds:.1} s</b></div>
  <div>Best improvements<b>{improvements}</b></div>
  <div>Lineages total<b>{lineage_total}</b></div>
  <div>Lineages died<b>{killed}</b></div>
  <div>Threads<b>{threads}</b></div>
  <div>Stopped by<b style="font-size:14px">{stopped}</b></div>
</section>
"#,
        title = escape(&loaded.spec.title),
        lineages = search.lineages,
        children = search.children_per_generation,
        members = search.members_per_lineage,
        grace = search.lineage_grace_generations,
        window = search.improvement_window_generations,
        share = search.min_improvement_share * 100.0,
        leaders = search.leaders,
        final_score = outcome.best.score.round(),
        first_score = trace
            .improvements
            .first()
            .map_or(0.0, |record| record.score)
            .round(),
        generations = stats.generations,
        evaluations = stats.evaluations,
        seconds = stats.milliseconds as f64 / 1000.0,
        cpu_seconds = stats.cpu_milliseconds as f64 / 1000.0,
        improvements = trace.improvements.len().saturating_sub(1),
        lineage_total = trace.lineages.len(),
        threads = stats.threads,
        stopped = escape(stats.stopped_because.as_deref().unwrap_or("budget")),
    );
    if !trace.improvements.is_empty() {
        let _ = write!(
            html,
            r#"<h2>Result</h2><img class="final" src="steps/{:03}.svg" alt="Final layout">"#,
            trace.improvements.len() - 1
        );
    }
    let _ = write!(
        html,
        r#"<h2>Score by generation</h2>
<p class="legend"><span><i style="background:var(--best)"></i>best score</span><span><i style="background:var(--median)"></i>median of lineage bests</span><span><i style="background:var(--good)"></i>living lineage</span><span><i style="background:var(--bad)"></i>dead lineage</span></p>
{}
<h2>Lineages</h2>
<div class="table-wrap"><table><thead><tr><th>Lineage</th><th class="n">Born</th><th class="n">Died</th><th class="n">Score at birth</th><th class="n">Last score</th><th class="n">Improvement</th><th>Cause of death</th></tr></thead><tbody>
"#,
        chart(&trace.generations, &trace.lineages)
    );
    for lineage in lineage_rows {
        let first = lineage.history.first().map_or(0.0, |entry| entry.1);
        let last = lineage.history.last().map_or(0.0, |entry| entry.1);
        let is_winner = lineage.id == winner;
        let _ = writeln!(
            html,
            r#"<tr{}><td>{}{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td>{}</td></tr>"#,
            if is_winner { r#" class="win""# } else { "" },
            lineage.id,
            if is_winner { " ★" } else { "" },
            lineage.born_generation,
            lineage
                .died_generation
                .map_or("—".to_string(), |died| died.to_string()),
            first.round(),
            last.round(),
            (first - last).round(),
            escape(lineage.death_cause.as_deref().unwrap_or("alive"))
        );
    }
    html.push_str("</tbody></table></div>\n<h2>Generations</h2>\n<div class=\"table-wrap\"><table><thead><tr><th class=\"n\">Generation</th><th class=\"n\">Time, s</th><th class=\"n\">Evaluations</th><th class=\"n\">Children</th><th class=\"n\">Lineages</th><th class=\"n\">Died</th><th class=\"n\">Best</th><th class=\"n\">Lineage median</th><th class=\"n\">Worst lineage</th><th>Best metrics</th></tr></thead><tbody>\n");
    for record in &trace.generations {
        let _ = writeln!(
            html,
            r#"<tr><td class="n">{}</td><td class="n">{:.1}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td><small>{}</small></td></tr>"#,
            record.generation,
            record.milliseconds as f64 / 1000.0,
            record.evaluations,
            record.children,
            record.lineages,
            record.killed,
            record.best.round(),
            record.median.round(),
            record.worst.round(),
            parts_text(&record.best_parts)
        );
    }
    html.push_str("</tbody></table></div>\n<h2>Mutations</h2>\n<div class=\"table-wrap\"><table><thead><tr><th>Mutation</th><th class=\"n\">Tries</th><th class=\"n\">Beat parent</th><th class=\"n\">New best</th></tr></thead><tbody>\n");
    for (kind, stats) in operations {
        let share = if stats.tried > 0 {
            (100.0 * stats.better_than_parent as f64 / stats.tried as f64).round()
        } else {
            0.0
        };
        let _ = writeln!(
            html,
            r#"<tr><td>{} <small><code>{}</code></small></td><td class="n">{}</td><td class="n">{} ({share}%)</td><td class="n">{}</td></tr>"#,
            escape(operation_title(kind)),
            escape(kind),
            stats.tried,
            stats.better_than_parent,
            stats.new_best
        );
    }
    let final_parts: Vec<(String, f64)> = outcome
        .best
        .summary
        .score
        .parts
        .iter()
        .map(|(name, value)| (name.to_string(), *value))
        .collect();
    let _ = write!(
        html,
        "</tbody></table></div>\n<h2>Final score by metric</h2>\n<p>{}</p>\n<h2>Best layout improvements</h2>\n<p class=\"muted\">Each step is a new best layout. Green numbers are metrics that went down, red ones went up.</p>\n",
        parts_text(&final_parts)
    );
    for (index, improvement) in trace.improvements.iter().enumerate() {
        let previous = index
            .checked_sub(1)
            .map(|previous| &trace.improvements[previous]);
        let delta: Vec<String> = parts_delta(
            previous.map(|record| record.parts.as_slice()),
            &improvement.parts,
        )
        .into_iter()
        .map(|(name, difference)| {
            format!(
                r#"<span class="{}">{} {}{}</span>"#,
                if difference < 0.0 { "good" } else { "bad" },
                escape(&name),
                if difference > 0.0 { "+" } else { "" },
                difference.round()
            )
        })
        .collect();
        let kind = improvement.operation.split(' ').next().unwrap_or("init");
        let change = previous
            .map(|previous| {
                format!(
                    " <small>({})</small>",
                    (improvement.score - previous.score).round()
                )
            })
            .unwrap_or_default();
        let cause = if improvement.cause.is_empty() {
            String::new()
        } else {
            format!(" · cause: {}", escape(cause_title(&improvement.cause)))
        };
        let _ = writeln!(
            html,
            r#"<article class="step"><header><b>Step {index}</b> · generation {} · evaluation {} · {:.1} s <span class="score">score {}{change}</span></header>
<p>{}: <code>{}</code>{cause} · lineage {} · generations in lineage {}</p>{}
<img src="steps/{index:03}.svg" alt="Step {index}" loading="lazy"></article>"#,
            improvement.generation,
            improvement.evaluations,
            improvement.milliseconds as f64 / 1000.0,
            improvement.score.round(),
            escape(operation_title(kind)),
            escape(&improvement.operation),
            improvement.lineage,
            improvement.depth,
            if delta.is_empty() {
                String::new()
            } else {
                format!("\n<p class=\"delta\">{}</p>", delta.join(" "))
            }
        );
    }
    html.push_str("</main></body></html>\n");
    let file = folder.join("index.html");
    std::fs::write(&file, html).map_err(|error| format!("{}: {error}", file.display()))
}

/// All variants of a search move by name on the genes; the parent summary gives routes to moves that need them.
fn op_variants(
    graph: &DiagramGraph,
    genes: &Laying,
    parent: &EvaluationSummary,
    op: &str,
    targets: &[String],
    settings: &Settings,
) -> Result<Vec<Laying>, String> {
    use crate::placement::mutations as m;
    let mut random = crate::random::Random::new(settings.search.random_seed);
    let limit = 64;
    let target = |index: usize| -> Result<&str, String> {
        targets.get(index).map(String::as_str).ok_or_else(|| format!("--op {op}: target {} is missing", index + 1))
    };
    let node = |index: usize| -> Result<usize, String> {
        let id = target(index)?;
        graph.nodes.iter().position(|node| node.id == id).ok_or_else(|| format!("no node {id}"))
    };
    let edge = |index: usize| -> Result<usize, String> {
        let id = target(index)?;
        graph.edges.iter().position(|edge| edge.id == id).ok_or_else(|| format!("no relation {id}"))
    };
    let fan = |index: usize| -> Result<usize, String> {
        let id = target(index)?;
        graph.fans.iter().position(|fan| fan.id == id).ok_or_else(|| format!("no fan {id}"))
    };
    let container = |index: usize| -> Result<usize, String> {
        let id = target(index)?;
        graph.containers.iter().position(|container| container.id == id).ok_or_else(|| format!("no container {id}"))
    };
    let all_edges: Vec<usize> = (0..graph.edges.len()).collect();
    Ok(match op {
        // The unit kind, then its id, then the goals of a node: `slots`, `trade`; without them — every goal.
        "move-unit" => {
            let unit = match target(0)? {
                "node" => m::Unit::Node(node(1)?),
                "fan" => m::Unit::Fan(fan(1)?),
                "container" => m::Unit::Container(container(1)?),
                // A rigid group is named by any of its nodes.
                "group" => {
                    let node = node(1)?;
                    m::Unit::Group(
                        graph.rigid_of_node[node]
                            .ok_or_else(|| format!("node {} stands in no strict flow", graph.nodes[node].id))?,
                    )
                }
                _ => return Err(format!("--op move-unit: the first target is one of {}", TRY_UNITS.join(", "))),
            };
            let goals = match targets.get(2).map(String::as_str) {
                None => m::Goals::All,
                Some("slots") => m::Goals::Slots,
                Some("trade") => m::Goals::Trade,
                Some(_) => return Err("--op move-unit: the goals are slots or trade".to_string()),
            };
            m::move_unit(graph, genes, unit, goals, &mut random, limit)
        }
        "swap-containers" => {
            let pair = [container(0)?, container(1)?];
            if let Some(&cell) = pair.iter().find(|&&container| graph.containers[container].area.is_some()) {
                return Err(format!("--op swap-containers: {} is a cell of the grid; cells keep the order of the spec", graph.containers[cell].id));
            }
            m::swap_containers(graph, genes, pair[0], pair[1]).into_iter().collect()
        }
        "flow-kind" => (0..graph.flows.len())
            .filter(|&flow| graph.flows[flow].kind == crate::flows::FlowKind::Auto)
            .flat_map(|flow| {
                let current = crate::flows::kind_of(graph, genes, flow);
                crate::flows::CONCRETE_KINDS
                    .iter()
                    .filter(move |kind| **kind != current)
                    .filter_map(move |&kind| m::set_flow_kind(graph, genes, flow, kind))
            })
            .collect(),
        // Without targets — every relation anew: the baseline a move is compared with.
        // `swap-ports` alone: every two lines of one side that run together and meet, as the pass after the search.
        "reroute" if targets.len() == 1 && targets[0] == "swap-ports" => {
            crate::routing::reroutes::swaps_of_crossing_sides(graph, genes, parent, &mut random, limit)
        }
        // `chain-ports`: every band chain off one level, a band on the port level with the other, as the pass after
        // the search.
        "reroute" if targets.len() == 1 && targets[0] == "chain-ports" => {
            let mut children = crate::routing::reroutes::chain_level_children(graph, genes, parent, limit);
            children.extend(crate::routing::reroutes::chain_whole_children(graph, genes, parent, limit));
            children
        }
        "reroute" => {
            let (edges, nodes);
            let restriction = match targets.first().map(String::as_str) {
                None => crate::routing::reroutes::Reroute::Edges(&all_edges),
                Some("edges") => {
                    edges = [edge(1)?];
                    crate::routing::reroutes::Reroute::Edges(&edges)
                }
                Some("near") => {
                    edges = [edge(1)?];
                    crate::routing::reroutes::Reroute::Near(&edges)
                }
                Some("sides") => crate::routing::reroutes::Reroute::Sides(edge(1)?),
                Some("other-port") => crate::routing::reroutes::Reroute::OtherPort(edge(1)?),
                Some("swap-ports") => crate::routing::reroutes::Reroute::SwapPorts(edge(1)?, edge(2)?),
                Some("fan-side") => crate::routing::reroutes::Reroute::FanSide(fan(1)?),
                Some("rails+") => {
                    nodes = [node(1)?];
                    crate::routing::reroutes::Reroute::AddRails(&nodes)
                }
                Some("rails-") => crate::routing::reroutes::Reroute::DropRails,
                Some(_) => return Err(format!("--op reroute: the first target is one of {}", TRY_REROUTES.join(", "))),
            };
            crate::routing::reroutes::reroute(graph, genes, parent, restriction, &mut random, &settings.search, limit)
        }
        // The fan, then `join` for the fan joined where its members stand; without it — every place.
        "place-fan" => {
            let places = match targets.get(1).map(String::as_str) {
                None => m::FanPlaces::All,
                Some("join") => m::FanPlaces::Join,
                Some(_) => return Err("--op place-fan: the second target is join".to_string()),
            };
            m::place_fan(graph, genes, fan(0)?, places, &mut random, limit)
        }
        // Without targets — every scope from every side, every unit. With targets: the scope, then the node of
        // `unit`, then the side; without a side — all four.
        "compact" => {
            let (chain, near) = (settings.search.compact_chain_depth, true);
            let scope = match targets.first().map(String::as_str) {
                None => None,
                Some("empty") => Some(m::CompactScope::Empty),
                Some("outer") => Some(m::CompactScope::Outer),
                Some("all") => Some(m::CompactScope::All),
                Some("unit") => Some(m::CompactScope::Unit(node(1)?)),
                Some(_) => return Err(format!("--op compact: the first target is one of {}", m::COMPACT_SCOPES.join(", "))),
            };
            match scope {
                None => m::compact_all_sides(graph, genes, &settings.search, true),
                Some(scope) => {
                    let side = targets.get(if matches!(scope, m::CompactScope::Unit(_)) { 2 } else { 1 });
                    let sides: Vec<usize> = match side {
                        None => (0..crate::slots::SIDES).collect(),
                        Some(name) => vec![m::COMPACT_SIDES.iter().position(|side| side == name).ok_or_else(|| {
                            format!("--op compact: the side is one of {}", m::COMPACT_SIDES.join(", "))
                        })?],
                    };
                    sides.into_iter().flat_map(|side| m::compact_variants(graph, genes, scope, side, chain, near)).collect()
                }
            }
        }
        // Without targets — every refold of every frame, the children of the pass after the search; with a container —
        // the refolds of its content.
        // The children of one round of the obvious moves of compactness, the pass after the search
        // (`search.final_compactions`).
        "compaction" => crate::placement::mutations::compaction_children(graph, genes, &settings.search),
        // The children of one round of the obvious moves of the flow (`search.final_flow_moves`), scored here on the
        // parent's routes as every --op is; the pass routes them anew.
        "flow" => crate::placement::mutations::flow_children(graph, genes, &settings.search),
        "refold" => match targets.first() {
            None => crate::placement::mutations::refolds_of_every_frame(graph, genes),
            Some(_) => crate::placement::mutations::refold_frame(graph, genes, container(0)?),
        },
        _ => return Err(format!("--op: one of {}", TRY_OPS.join(", "))),
    })
}

/// Scores of variants with the parent's routes, best first; printed with their operation names.
fn best_variant(
    context: &EvaluationContext,
    genes: &Laying,
    parent: &EvaluationSummary,
    variants: Vec<Laying>,
    variant: Option<&str>,
) -> Result<Laying, String> {
    let count = variants.len();
    let variants: Vec<Laying> = variants
        .into_iter()
        .filter(|child| {
            variant.is_none_or(|text| child.operation == text || child.operation.starts_with(&format!("{text} ")))
        })
        .collect();
    if variants.is_empty() {
        return Err(match variant {
            Some(text) => format!("no variant named “{text}” among {count} on this layout"),
            None => "the move gives no variant on this layout".to_string(),
        });
    }
    let mut scored: Vec<(f64, Laying)> = variants
        .into_iter()
        .map(|mut child| {
            crate::placement::mutations::drop_stale_avoided(context.graph, genes, &mut child);
            (evaluate(context, &child, Some(parent)).score.total, child)
        })
        .collect();
    scored.sort_by(|first, second| first.0.total_cmp(&second.0));
    eprintln!(
        "  {} variants, scores {}",
        scored.len(),
        scored.iter().take(8).map(|(score, _)| format!("{score:.0}")).collect::<Vec<_>>().join(" ")
    );
    for (score, child) in &scored {
        eprintln!("  variant {score:.1} {}", child.operation);
    }
    Ok(scored.swap_remove(0).1)
}

/// The search's own choice on a layout: its defects, as many as the search considers, and every move that fits each
/// defect, tried with several random draws of the move's target. Prints one JSON line `defects: {...}` with each defect,
/// the chance the search picks it, and the best child of each move; returns the best child of all.
fn defect_choice(
    graph: &DiagramGraph,
    context: &EvaluationContext,
    settings: &Settings,
    genes: &Laying,
    parent: &EvaluationSummary,
    only: Option<&str>,
) -> Result<Laying, String> {
    use crate::placement::mutations as m;
    let search = &settings.search;
    let (defects, weights) = crate::placement::defects::search_defects(graph, genes, &parent.score, search);
    let names = |ids: &[usize], of: &dyn Fn(usize) -> String| ids.iter().map(|&id| of(id)).collect::<Vec<_>>();
    // A defect for the report: its table row and culprits by id.
    let describe = |of: &Laying, defect: &crate::score::Defect| {
        serde_json::json!({
            "kind": defect.kind.name(),
            "row": crate::placement::defects::row_of(graph, of, defect).name(),
            "penalty": defect.penalty,
            "weight": search.defect_weight(defect.kind.name()),
            "nodes": names(&defect.nodes, &|node| graph.nodes[node].id.clone()),
            "edges": names(&defect.edges, &|edge| graph.edges[edge].id.clone()),
            "containers": names(&defect.containers, &|container| graph.containers[container].id.clone()),
            "fan": defect.fan.map(|fan| graph.fans[fan].id.clone()),
        })
    };
    // Every defect of the layout in the order the search ranks them; the first `considered` are those it chooses from.
    let (ranked, _) = crate::placement::defects::search_defects(
        graph,
        genes,
        &parent.score,
        &crate::settings::SearchSettings { defects_considered: usize::MAX, ..search.clone() },
    );
    let all: Vec<serde_json::Value> = ranked.iter().map(|defect| describe(genes, defect)).collect();
    if defects.is_empty() {
        eprintln!("defects: {}", serde_json::json!({"defects": [], "all": all, "considered": search.defects_considered}));
        return Err("the layout has no defects".to_string());
    }
    let total: f64 = weights.iter().sum();
    let mut report = Vec::new();
    let mut best: Option<(f64, Laying)> = None;
    let mut rows_seen: Vec<String> = Vec::new();
    for (defect, weight) in defects.iter().zip(&weights) {
        let row = crate::placement::defects::row_of(graph, genes, defect);
        let first_of_row = !rows_seen.contains(&row.name());
        rows_seen.push(row.name());
        let moves = crate::placement::defects::move_chances(graph, genes, defect, search);
        let mut tried = Vec::new();
        for &(mutation, is_main, chance) in &moves {
            // Several draws of the move's own random choices: target node, relation, container, variant order.
            let mut children: Vec<Laying> = Vec::new();
            let draws = 16;
            let mut hits: crate::hashing::HashMap<String, usize> = crate::hashing::HashMap::default();
            for draw in 0..draws {
                let mut random = crate::random::Random::new(search.random_seed.wrapping_add(draw));
                let mut seen = crate::hashing::HashSet::default();
                for mut child in m::apply_mutation(graph, genes, defect, mutation, &mut random, search) {
                    m::drop_stale_avoided(graph, genes, &mut child);
                    if seen.insert(child.operation.clone()) {
                        *hits.entry(child.operation.clone()).or_default() += 1;
                    }
                    if !children.iter().any(|other| other.operation == child.operation) {
                        children.push(child);
                    }
                }
            }
            let mut scored: Vec<(f64, Laying)> = children
                .into_iter()
                .map(|child| (evaluate(context, &child, Some(parent)).score.total, child))
                .collect();
            scored.sort_by(|first, second| first.0.total_cmp(&second.0));
            let top = scored.first().map(|(score, child)| {
                let after = evaluate(context, child, Some(parent)).score;
                serde_json::json!({"score": score, "operation": child.operation,
                    "draws": hits.get(&child.operation).copied().unwrap_or(0) as f64 / draws as f64,
                    "defects": after.defects.iter().map(|defect| describe(child, defect)).collect::<Vec<_>>()})
            });
            tried.push(serde_json::json!({"move": format!("{mutation:?}"), "main": is_main, "chance": chance,
                "children": scored.len(), "best": top}));
            let wanted = only.is_none_or(|name| first_of_row && name == format!("{}|{mutation:?}", row.name()));
            if wanted
                && let Some((score, mut child)) = scored.into_iter().next()
                && best.as_ref().is_none_or(|(best_score, _)| score < *best_score)
            {
                child.cause = format!("{} {mutation:?}", defect.kind.name());
                best = Some((score, child));
            }
        }
        report.push(serde_json::json!({
            "kind": defect.kind.name(),
            "row": row.name(),
            "penalty": defect.penalty,
            "chance": weight / total,
            "main": row.moves.iter().find(|entry| entry.main).map(|entry| format!("{:?}", entry.mutation)),
            "nodes": names(&defect.nodes, &|node| graph.nodes[node].id.clone()),
            "edges": names(&defect.edges, &|edge| graph.edges[edge].id.clone()),
            "containers": names(&defect.containers, &|container| graph.containers[container].id.clone()),
            "fan": defect.fan.map(|fan| graph.fans[fan].id.clone()),
            "moves": tried,
        }));
    }
    let (_, mut child) = best.ok_or("no move for the layout's defects gives a child")?;
    eprintln!(
        "defects: {}",
        serde_json::json!({"defects": report, "chosen": child.cause, "all": all, "considered": search.defects_considered})
    );
    child.operation = format!("{} ← {}", child.operation, child.cause);
    Ok(child)
}

/// Human-readable names of mutations and causes.
fn operation_title(kind: &str) -> &str {
    match kind {
        "init" => "initial layout",
        "move_unit near node" => "node into a neighbouring slot",
        "move_unit line node" => "node onto a neighbour's line",
        "move_unit flow node" => "node to the flow side of a neighbour",
        "move_unit centre node" => "node into the centre of its neighbours",
        "move_unit trade node" => "two nodes of a line trade places",
        "move_unit near group" => "group or tall node into neighbouring slots",
        "move_unit line group" => "tall node onto a neighbour's line",
        "move_unit flow group" => "tall node to the flow side of a neighbour",
        "move_unit centre group" => "tall node into the centre of its neighbours",
        "move_unit trade group" => "tall node and the nodes of the slots it takes trade places",
        "move_unit near fan" => "fan block shift",
        "move_unit near container" => "container shift",
        "place_fan" => "fan block placed",
        "place_fan right" | "place_fan left" | "place_fan below" | "place_fan above" => {
            "fan block placed beside the shared node"
        }
        "place_fan reverse" => "fan block reversed",
        "place_fan line" => "fan lined up",
        "reroute" => "reroute",
        "reroute edges" => "reroute of given relations",
        "reroute near" => "rip-up and reroute with neighbours",
        "reroute sides" => "reroute with a port side forbidden",
        "reroute other-port" => "reroute with a port forbidden: another port of the side",
        "reroute swap-ports" => "reroute with two lines of a side trading their ports and rails",
        "reroute chain-ports" => "reroute with a band of a chain on the port level with the other band",
        "reroute fan-side" => "reroute with one side for fan branches",
        "reroute free-side" => "reroute onto the side of a bundle, a relation the other way off it",
        "reroute rails+" => "reroute with rails added to a corridor",
        "reroute rails-" => "reroute with rails taken off a corridor",
        "compact empty" => "compaction: empty rows and columns removed",
        "compact outer" => "compaction: the outermost line of a side goes inward",
        "compact all" => "compaction: all units pulled towards a side",
        "compact unit" => "compaction: one unit a slot towards a side",
        "refold under" | "refold beside" => "refold: a frame under or beside its sibling in its cell",
        "refold wrap" => "refold: the content of a frame in another number of columns or rows",
        other => other,
    }
}

fn cause_title(cause: &str) -> &str {
    match cause {
        "unrouted" => "unrouted relation",
        "complexRoute" => "complex route",
        "crossing" => "crossing",
        "reverse" => "reverse direction",
        "sharedPort" => "shared port",
        "fan" => "fan",
        "label" => "label without a place",
        "labelPoor" => "poor label place",
        "frame" => "frames",
        "containerEmpty" => "empty space in a frame",
        "gridOffCentre" => "content off the centre of its cell",
        "flowGap" => "flow gap",
        "compact" => "compaction of a layout with no defects",
        "random_move" => "random move",
        "random_compact" => "random compaction",
        "random_swap_containers" => "random swap of containers",
        "random_flow_kind" => "random flow kind",
        "local" => "leaders' probe",
        other => other,
    }
}

fn chart(generations: &[GenerationRecord], lineages: &BTreeMap<usize, LineageRecord>) -> String {
    if generations.is_empty() {
        return String::new();
    }
    let (width, height) = (900.0, 280.0);
    let (left, right, top, bottom) = (56.0, 12.0, 12.0, 28.0);
    let best: Vec<f64> = generations.iter().map(|record| record.best).collect();
    let median: Vec<f64> = generations.iter().map(|record| record.median).collect();
    let low = best.iter().copied().fold(f64::INFINITY, f64::min);
    let mut sorted_median = median.clone();
    sorted_median.sort_by(f64::total_cmp);
    let high = best[0].max(
        sorted_median
            .get(sorted_median.len() * 9 / 10)
            .copied()
            .unwrap_or(best[0]),
    );
    let x = |index: usize| {
        left + index as f64 / (generations.len().max(2) - 1) as f64 * (width - left - right)
    };
    let y = |value: f64| {
        top + (1.0 - (value.min(high) - low) / (high - low).max(1.0)) * (height - top - bottom)
    };
    let line = |values: &[f64]| {
        values
            .iter()
            .enumerate()
            .map(|(index, &value)| format!("{:.1},{:.1}", x(index), y(value)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out = format!(
        r#"<svg viewBox="0 0 {width} {height}" class="chart" role="img" aria-label="Score by generation">"#
    );
    for value in [low, (low + high) / 2.0, high] {
        let _ = write!(
            out,
            r#"<text x="{}" y="{}" text-anchor="end">{}</text><line x1="{left}" x2="{}" y1="{y0}" y2="{y0}" class="grid"/>"#,
            left - 6.0,
            y(value) + 4.0,
            value.round(),
            width - right,
            y0 = y(value)
        );
    }
    out.push_str(r#"<g class="trails">"#);
    for lineage in lineages.values() {
        let points: Vec<String> = lineage
            .history
            .iter()
            .filter_map(|(generation, value)| {
                generations
                    .iter()
                    .position(|record| record.generation == *generation)
                    .map(|index| format!("{:.1},{:.1}", x(index), y(*value)))
            })
            .collect();
        let death = lineage
            .died_generation
            .map(|died| {
                format!(
                    ": died in generation {died}, {}",
                    escape(lineage.death_cause.as_deref().unwrap_or(""))
                )
            })
            .unwrap_or_default();
        let _ = write!(
            out,
            r#"<polyline points="{}" class="{}"><title>lineage {}{death}</title></polyline>"#,
            points.join(" "),
            if lineage.died_generation.is_some() {
                "dead"
            } else {
                "alive"
            },
            lineage.id
        );
    }
    let _ = write!(
        out,
        r#"</g><polyline points="{}" class="median"/><polyline points="{}" class="best"/><text x="{left}" y="{}">generation {}</text><text x="{}" y="{}" text-anchor="end">generation {}</text></svg>"#,
        line(&median),
        line(&best),
        height - 8.0,
        generations[0].generation,
        width - right,
        height - 8.0,
        generations[generations.len() - 1].generation
    );
    out
}

fn parts_text(parts: &[(String, f64)]) -> String {
    let mut sorted: Vec<&(String, f64)> = parts
        .iter()
        .filter(|(_, value)| value.abs() >= 1.0)
        .collect();
    sorted.sort_by(|first, second| second.1.total_cmp(&first.1));
    sorted
        .iter()
        .map(|(name, value)| format!("{} {}", escape(name), value.round()))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Difference of metrics between neighbouring improvements: decreased ones first.
fn parts_delta(
    previous: Option<&[(String, f64)]>,
    current: &[(String, f64)],
) -> Vec<(String, f64)> {
    let mut names: Vec<&String> = current.iter().map(|(name, _)| name).collect();
    if let Some(previous) = previous {
        names.extend(previous.iter().map(|(name, _)| name));
    }
    names.sort();
    names.dedup();
    let value = |parts: &[(String, f64)], name: &str| {
        parts
            .iter()
            .find(|(part, _)| part == name)
            .map_or(0.0, |(_, value)| *value)
    };
    let mut delta: Vec<(String, f64)> = names
        .into_iter()
        .map(|name| {
            (
                name.clone(),
                value(current, name) - previous.map_or(0.0, |previous| value(previous, name)),
            )
        })
        .filter(|(_, difference)| difference.abs() >= 1.0)
        .collect();
    delta.sort_by(|first, second| first.1.total_cmp(&second.1));
    delta
}

/// The corrections of a row of the defect table: the correction loop's row of its kind and case, or none.
fn corrections_of_row(row: &crate::placement::defects::DefectRow) -> &'static [crate::routing::corrections::CorrectionEntry] {
    crate::routing::corrections::CORRECTIONS
        .iter()
        .find(|other| other.kind == row.kind && other.case == row.case)
        .map_or(&[], |other| other.corrections)
}

/// The defect table as JSON: one object per row, with the moves and the main move the settings leave in the row.
pub fn defects_table_json(settings: &crate::settings::SearchSettings) -> serde_json::Value {
    serde_json::Value::Array(
        crate::placement::defects::DEFECTS
            .iter()
            .map(|row| {
                let moves: Vec<&crate::placement::defects::MoveEntry> = row.moves.iter().collect();
                let main = moves.iter().find(|entry| entry.main);
                serde_json::json!({
                    "kind": row.kind.name(),
                    "case": row.case.name(),
                    "parts": row.parts(),
                    "what": row.what,
                    "culprits": row.culprits,
                    "main": main.map(|entry| format!("{:?}", entry.mutation)),
                    "main_why": main.map(|entry| entry.why),
                    "fallback_chance": row.fallback_chance(settings),
                    "fallbacks": moves.iter().filter(|entry| !entry.main).map(|entry| serde_json::json!({
                        "move": format!("{:?}", entry.mutation),
                        "why": entry.why,
                    })).collect::<Vec<_>>(),
                    "search_order": moves.iter().map(|entry| format!("{:?}", entry.mutation)).collect::<Vec<_>>(),
                    "corrections": corrections_of_row(row).iter().filter(|entry| entry.enabled(settings)).map(|entry| serde_json::json!({
                        "move": format!("{:?}", entry.correction),
                        "why": entry.why,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The defect table as text: part → defect → main move → fallbacks | corrections, as the settings leave them.
pub fn defects_table_text(settings: &crate::settings::SearchSettings) -> String {
    let mut out = String::new();
    for row in crate::placement::defects::DEFECTS {
        let kind = if row.case == crate::score::Case::Always {
            row.kind.name().to_string()
        } else {
            format!("{} ({})", row.kind.name(), row.case.name())
        };
        let moves: Vec<&crate::placement::defects::MoveEntry> = row.moves.iter().collect();
        let main = moves
            .iter()
            .find(|entry| entry.main)
            .map_or("no move".to_string(), |entry| format!("{:?}", entry.mutation));
        let fallbacks: Vec<String> = moves
            .iter()
            .filter(|entry| !entry.main)
            .map(|entry| format!("{:?}", entry.mutation))
            .collect();
        let corrections: Vec<String> = corrections_of_row(row)
            .iter()
            .filter(|entry| entry.enabled(settings))
            .map(|entry| format!("{:?}", entry.correction))
            .collect();
        let corrections = if corrections.is_empty() { String::new() } else { format!(" | {}", corrections.join(", ")) };
        out.push_str(&format!(
            "{:42} {:26} {:26} {}{corrections}\n",
            row.parts().join(", "),
            kind,
            main,
            fallbacks.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::routing::corrections::CORRECTIONS;
    use crate::placement::defects::DEFECTS;

    /// The correction loop's table follows the defect table: each of its rows is a row of the defect table, kind and
    /// case, in the defect table's order. A defect then finds the corrections of the row the search finds its moves in.
    #[test]
    fn the_corrections_follow_the_defect_rows() {
        let mut rows = DEFECTS.iter();
        for other in CORRECTIONS {
            assert!(
                rows.any(|row| row.kind == other.kind && row.case == other.case),
                "{:?} {}: no row of the defect table, or out of its order",
                other.kind,
                other.case.name()
            );
        }
    }
}
