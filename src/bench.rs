//! Search benchmark over specs: score, evaluations, generations, wall-clock and CPU time.
//! Quality is compared at an equal number of evaluations: the result does not depend on machine load.
//! Specs and seeds run one after another: parallel runs share cores and distort timings.

use crate::evaluation::EvaluationContext;
use crate::evolution::search_layout;
use crate::graph::DiagramGraph;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::spec::load_spec;
use serde::Serialize;
use std::path::Path;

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
    pub fan_label_leaf: f64,
}

pub fn run_bench(
    spec_files: &[&Path],
    seeds: &[u32],
    settings: &Settings,
) -> Result<Vec<BenchRow>, String> {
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
    for file in spec_files {
        let loaded = load_spec(file)?;
        loaded.spec.refuse_sequence(file)?;
        let sizes = RailSizes::new(&loaded.spec, &settings.sizes);
        let mut graph = DiagramGraph::with_spans(&loaded.spec, &sizes.node_span)?;
        if settings.routing.strict_one_way {
            graph.keep_one_way_strict_fans();
        }
        if settings.routing.strict_sides {
            graph.join_strict_fans();
        }
        let diagram = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("?")
            .to_string();
        for &seed in seeds {
            let mut seeded = settings.clone();
            seeded.search.random_seed = seed;
            let context = EvaluationContext::new(&graph, &sizes, &seeded);
            let outcome = search_layout(&context, None, &mut |_| {});
            let score = &outcome.best.summary.score;
            let unrouted_penalty = score
                .parts
                .iter()
                .find(|(name, _)| *name == "unrouted")
                .map_or(0.0, |(_, value)| *value);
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
                fan_label_leaf: score
                    .parts
                    .iter()
                    .find(|(name, _)| *name == "fanLabelLeaf")
                    .map_or(0.0, |(_, value)| *value),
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
            if crate::evaluation::stats::enabled() {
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
                let [children, same, kept, inherited, changed] = crate::evaluation::stats::take();
                println!(
                    "    stats: children {children}, same lattice {same} ({:.0}%), relations kept {kept}, laid on the parent's path {inherited} ({:.0}%), rerouted by the move {changed}",
                    100.0 * same as f64 / children.max(1) as f64,
                    100.0 * inherited as f64 / kept.max(1) as f64
                );
                let [valid, repaired, invalid] = crate::evaluation::stats::take_built();
                let built = (valid + repaired + invalid).max(1) as f64;
                println!(
                    "    built: valid {valid}, repaired {repaired} ({:.1}%), invalid {invalid} ({:.1}%)",
                    100.0 * repaired as f64 / built,
                    100.0 * invalid as f64 / built
                );
            }
            rows.push(row);
        }
    }
    Ok(rows)
}
