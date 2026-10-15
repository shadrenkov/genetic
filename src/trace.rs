//! Search progress report: HTML with a score chart by generation, lineages, mutations and an improvement feed
//! with a snapshot of each new best layout. Written with `draw --trace <folder>`.

use crate::compaction::compact_layout;
use crate::evaluation::{EvaluationContext, evaluate};
use crate::evolution::{GenerationRecord, LineageRecord, SearchOutcome};
use crate::geometry::build_geometry;
use crate::graph::DiagramGraph;
use crate::icons::IconFolder;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::spec::LoadedSpec;
use crate::svg::{escape, render_svg};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

/// Human-readable names of mutations and causes.
fn operation_title(kind: &str) -> &str {
    match kind {
        "init" => "initial layout",
        "move_unit near node" => "node into a neighbouring cell",
        "move_unit line node" => "node onto a neighbour's line",
        "move_unit flow node" => "node to the flow side of a neighbour",
        "move_unit centre node" => "node into the centre of its neighbours",
        "move_unit trade node" => "two nodes of a line trade places",
        "move_unit near group" => "group or tall node into neighbouring cells",
        "move_unit line group" => "tall node onto a neighbour's line",
        "move_unit flow group" => "tall node to the flow side of a neighbour",
        "move_unit centre group" => "tall node into the centre of its neighbours",
        "move_unit trade group" => "tall node and the nodes of the cells it takes trade places",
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
        "reroute fan-side" => "reroute with one side for fan branches",
        "reroute rails+" => "reroute with rails added to a corridor",
        "reroute rails-" => "reroute with rails taken off a corridor",
        "compact empty" => "compaction: empty rows and columns removed",
        "compact outer" => "compaction: the outermost line of a side goes inward",
        "compact all" => "compaction: all units pulled towards a side",
        "compact unit" => "compaction: one unit a cell towards a side",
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

pub fn write_trace_report(
    folder: &Path,
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    outcome: &SearchOutcome,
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
    let mut operations: Vec<(&String, &crate::evolution::OperationStats)> =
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
