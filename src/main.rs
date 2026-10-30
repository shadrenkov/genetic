//! Genetic — architecture diagram engine: genetic layout search on a rail grid, geometry and SVG.
//!
//! A spec of the kind sequence skips the search: spec (spec) → geometry (sequence) → SVG (svg).
//! Stages: spec (spec) → graph (graph) → layout search (evolution: placement, mutations, workers;
//! each candidate is evaluated in evaluation: grid, router, labels, score) → compaction (compaction) →
//! pixel geometry (geometry) → SVG (svg, icons). File formats — files. Node types, their icons and brands
//! live in the engine folder (home). The engine knows nothing about where diagrams live or how they link:
//! links, icons and texts come in the spec and settings.

mod bench;
mod check;
mod compaction;
mod defects;
mod evaluation;
mod evolution;
mod fans;
mod files;
mod flows;
mod fonts;
mod gantt;
mod genes;
mod geometry;
mod graph;
mod grid;
mod hints;
mod home;
mod hub_paths;
mod hubs;
mod icons;
mod labels;
mod mutations;
mod pipeline;
mod placement;
mod previous;
mod rails;
mod random;
mod router;
mod score;
mod sequence;
mod settings;
mod sizes;
mod spec;
mod svg;
mod text;
mod tones;
mod trace;
mod workers;

use clap::{Args, Parser, Subcommand};
use home::Home;
use pipeline::{LayoutRequest, OutputNames, run_layout, run_redraw};
use settings::Settings;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "genetic",
    version,
    about = "Architecture diagram engine: layout, geometry and SVG from a spec"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Draws a diagram from a spec: searches for a layout, writes <name>.svg, which carries the spec and the layout.
    /// The layout of the picture already there is the previous one: carried onto the spec, it becomes one of the
    /// search lineages. A sequence and a Gantt chart are drawn at once, the search options are ignored.
    Draw {
        /// Spec file.
        spec: PathBuf,
        #[command(flatten)]
        common: CommonOptions,
        #[command(flatten)]
        search: SearchOptions,
        /// Search report folder: index.html and snapshots of improvements.
        #[arg(long)]
        trace: Option<PathBuf>,
        /// Do not print search progress.
        #[arg(long)]
        quiet: bool,
        /// A new arrangement: the layout of the picture already there is left out.
        #[arg(long, conflicts_with = "layout")]
        fresh: bool,
        /// For debugging: the previous layout given explicitly, a picture or a layout JSON, in place of the picture
        /// already there.
        // The alias `--previous` is kept for callers written before the layout moved into the picture.
        #[arg(long, alias = "previous")]
        layout: Option<PathBuf>,
    },
    /// Draws the diagram again from the layout its picture <name>.svg carries, no search: after editing texts, links,
    /// types or icons. A sequence and a Gantt chart have no layout: they are drawn anew from the spec.
    Redraw {
        spec: PathBuf,
        /// For debugging: the layout given explicitly, a picture or a layout JSON, in place of the picture already
        /// there. A sequence and a Gantt chart take none.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Write the exact score here: total and terms, for scripts that compare layouts.
        #[arg(long)]
        json: Option<PathBuf>,
        #[command(flatten)]
        common: CommonOptions,
    },
    /// Takes the spec back out of a picture: the text of the spec file, word for word, as it was drawn.
    Spec {
        /// Picture <name>.svg drawn by Genetic.
        picture: PathBuf,
        /// Write the spec into this file; without it the spec goes to the standard output.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Takes the layout back out of a picture as JSON, for debugging and for tools that read layouts.
    Layout {
        /// Picture <name>.svg drawn by Genetic from a search; a sequence and a Gantt chart carry no layout.
        picture: PathBuf,
        /// Write the layout into this file; without it the layout goes to the standard output.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// One move applied to a ready layout, no search: for debugging moves.
    Try {
        spec: PathBuf,
        /// The layout with its routes, a picture or a layout JSON. Without it the move starts from the initial
        /// placement of seed 1 with no fan split. The picture of the child carries the child's layout.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Split this fan before the move; repeat for several fans.
        #[arg(long)]
        split: Vec<String>,
        /// Put a node into a cell: id=row,column; repeat for several nodes.
        #[arg(long)]
        put: Vec<String>,
        /// Search move by name; its targets (node, relation, fan or container ids) follow in --target.
        /// `move-unit` takes the unit kind — node, fan or container — then its id, then for a node the goals: cells
        /// or trade.
        /// `reroute` without targets routes every relation anew; with targets the first one is the restriction —
        /// edges, near, sides, fan-side, rails+, rails- or orders — and the second its relation, fan or node.
        #[arg(long, conflicts_with = "put")]
        op: Option<String>,
        /// Target of --op; repeat for a second target.
        #[arg(long)]
        target: Vec<String>,
        /// Keep only variants of --op whose operation name is this text or starts with it and a space.
        #[arg(long)]
        variant: Option<String>,
        /// With --put: every relation is routed anew, not only those of the moved nodes.
        #[arg(long)]
        fresh: bool,
        /// The search's own choice: the layout's defects and every move that fits them; the best child wins.
        #[arg(long, conflicts_with_all = ["put", "op"])]
        defects: bool,
        #[command(flatten)]
        common: CommonOptions,
    },
    /// Defect table: score terms, the defect each yields, its main move and fallback moves.
    DefectsTable {
        /// Print the table as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Self-check of the engine on specs: invariants of the placement, the routes, the score and the moves.
    Check {
        specs: Vec<PathBuf>,
        /// Number of initial placements to build, seeds from 1.
        #[arg(long, default_value = "39")]
        placements: u32,
        /// A layout of the single spec, a picture or a layout JSON: its defects must add up to its score.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Only the initial placements: nothing is routed or scored.
        #[arg(long, conflicts_with_all = ["layout", "search"])]
        placements_only: bool,
        /// Also run short searches: the winner does not depend on the cut-off or on the thread count.
        #[arg(long)]
        search: bool,
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
        #[arg(long)]
        settings: Option<PathBuf>,
        /// Engine folder with node.types.toml and assets/; defaults to the one found from the binary upwards.
        #[arg(long)]
        home: Option<PathBuf>,
    },
    /// Search benchmark: score, evaluations and time on specs across seeds.
    Bench {
        specs: Vec<PathBuf>,
        /// Comma-separated seeds.
        #[arg(long, default_value = "1", value_delimiter = ',')]
        seeds: Vec<u32>,
        #[command(flatten)]
        search: SearchOptions,
        #[arg(long)]
        settings: Option<PathBuf>,
        /// JSON file with results.
        #[arg(long)]
        json: Option<PathBuf>,
    },
}

#[derive(Args)]
struct CommonOptions {
    /// TOML settings file on top of the built-in one.
    #[arg(long)]
    settings: Option<PathBuf>,
    /// Output folder; defaults to the spec's folder.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Diagram name in file names; defaults to the spec name without -spec and .json.
    #[arg(long)]
    name: Option<String>,
    /// Engine folder with node.types.toml and assets/; defaults to the one found from the binary upwards.
    #[arg(long)]
    home: Option<PathBuf>,
    /// TOML file with node types on top of node.types.toml: only named fields are merged.
    #[arg(long)]
    node_types: Option<PathBuf>,
    /// Source version label: the engine stores it in the layout and the SVG (data-source-version).
    #[arg(long)]
    source_version: Option<String>,
}

#[derive(Args)]
struct SearchOptions {
    /// Search seed.
    #[arg(long)]
    seed: Option<u32>,
    /// Time limit of the search: CPU time of all threads together, seconds.
    #[arg(long)]
    timeout: Option<f64>,
    /// Evaluation limit; without a time limit the result does not depend on machine load.
    #[arg(long)]
    evaluations: Option<usize>,
    /// Thread count; defaults to half of the cores.
    #[arg(long)]
    threads: Option<usize>,
}

impl CommonOptions {
    /// Settings on top of the built-in ones and node types from the engine folder.
    fn load(&self) -> Result<(Settings, Home), String> {
        let home = Home::locate(self.home.as_deref())?;
        let mut settings = Settings::load(self.settings.as_deref())?;
        settings.render.node_types = home.node_types(self.node_types.as_deref())?;
        Ok((settings, home))
    }
}

impl SearchOptions {
    fn apply(&self, settings: &mut Settings) {
        if let Some(seed) = self.seed {
            settings.search.random_seed = seed;
        }
        if let Some(timeout) = self.timeout {
            settings.search.cpu_budget_seconds = timeout;
        }
        if let Some(evaluations) = self.evaluations {
            settings.search.max_evaluations = evaluations;
            settings.search.cpu_budget_seconds = f64::INFINITY;
            settings.search.wall_budget_seconds = f64::INFINITY;
        }
        if let Some(threads) = self.threads {
            settings.search.threads = threads;
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Draw {
            spec,
            common,
            search,
            trace,
            quiet,
            fresh,
            layout,
        } => {
            let (mut settings, home) = common.load()?;
            search.apply(&mut settings);
            prepare_output(common.out.as_deref())?;
            if let Some(trace) = &trace {
                prepare_output(Some(trace))?;
            }
            let outputs = OutputNames::new(&spec, common.out.as_deref(), common.name.as_deref());
            if draw_direct(&spec, &settings, &outputs, &home, &common)? {
                return Ok(());
            }
            let request = LayoutRequest {
                spec_file: &spec,
                settings: &settings,
                outputs,
                icons: home.brands(&spec),
                quiet,
                source_version: common.source_version.as_deref(),
                trace_folder: trace.as_deref(),
                layout_file: layout.as_deref(),
                fresh,
            };
            let (outcome, _) = run_layout(&request)?;
            println!("{} → {}", spec.display(), request.outputs.svg.display());
            println!("  score {}", outcome.best.summary.score.summary());
            let stats = &outcome.stats;
            println!(
                "  evaluations {}, generations {}, threads {}, {:.1} s, cpu {:.1} s, seed {}{}",
                stats.evaluations,
                stats.generations,
                stats.threads,
                stats.milliseconds as f64 / 1000.0,
                stats.cpu_milliseconds as f64 / 1000.0,
                settings.search.random_seed,
                stats
                    .stopped_because
                    .as_ref()
                    .map(|reason| format!("; stopped: {reason}"))
                    .unwrap_or_default()
            );
            Ok(())
        }
        Command::Redraw {
            spec,
            layout,
            json,
            common,
        } => {
            let (settings, home) = common.load()?;
            prepare_output(common.out.as_deref())?;
            let outputs = OutputNames::new(&spec, common.out.as_deref(), common.name.as_deref());
            if draw_direct(&spec, &settings, &outputs, &home, &common)? {
                return Ok(());
            }
            let found = pipeline::found_layout(layout.as_deref(), &outputs)?.ok_or_else(|| {
                let picture = outputs.svg.display();
                match outputs.svg.exists() {
                    true => format!("redraw: no layout — {picture} carries none; run genetic draw"),
                    false => format!("redraw: no layout — there is no {picture}; run genetic draw"),
                }
            })?;
            let layout = found.file.clone();
            let (_, score) = run_redraw(
                &spec,
                found,
                &settings,
                &outputs,
                &home.brands(&spec),
                common.source_version.as_deref(),
            )?;
            println!("{} → {}", layout.display(), outputs.svg.display());
            println!("  score {}", score.summary());
            if let Some(json) = json {
                let parts: serde_json::Map<String, serde_json::Value> = score
                    .parts
                    .iter()
                    .map(|(name, value)| (name.to_string(), serde_json::json!(value)))
                    .collect();
                files::write_json(&json, &serde_json::json!({"total": score.total, "parts": parts}))?;
            }
            Ok(())
        }
        Command::Spec { picture, out } => {
            let svg = std::fs::read_to_string(&picture).map_err(|error| format!("{}: {error}", picture.display()))?;
            let text = svg::spec_in(&svg)
                .ok_or_else(|| format!("{}: the picture carries no spec — draw it again", picture.display()))?;
            match out {
                Some(out) => std::fs::write(&out, text).map_err(|error| format!("{}: {error}", out.display()))?,
                None => print!("{text}"),
            }
            Ok(())
        }
        Command::Layout { picture, out } => {
            let svg = std::fs::read_to_string(&picture).map_err(|error| format!("{}: {error}", picture.display()))?;
            let text = svg::layout_in(&svg)
                .ok_or_else(|| format!("{}: the picture carries no layout — draw it again", picture.display()))?;
            // Every field as the picture carries it, pretty: a person reads and edits it, --layout takes it back.
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|error| format!("{}: {error}", picture.display()))?;
            let pretty = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
            match out {
                Some(out) => std::fs::write(&out, format!("{pretty}\n")).map_err(|error| format!("{}: {error}", out.display()))?,
                None => println!("{pretty}"),
            }
            Ok(())
        }
        Command::Try {
            spec,
            layout,
            put,
            op,
            target,
            variant,
            defects,
            fresh,
            split,
            common,
        } => {
            let (settings, home) = common.load()?;
            prepare_output(common.out.as_deref())?;
            let outputs = OutputNames::new(&spec, common.out.as_deref(), common.name.as_deref());
            let moves = match op {
                _ if defects => pipeline::TryMove::Defects(variant),
                Some(op) => pipeline::TryMove::Op(op, target, variant),
                None => pipeline::TryMove::Put(
                    put.iter()
                        .map(|item| {
                            let (id, cell) = item.split_once('=').ok_or_else(|| format!("--put {item}: id=row,column"))?;
                            let (row, column) = cell.split_once(',').ok_or_else(|| format!("--put {item}: id=row,column"))?;
                            Ok((
                                id.to_string(),
                                row.parse::<i32>().map_err(|error| format!("--put {item}: {error}"))?,
                                column.parse::<i32>().map_err(|error| format!("--put {item}: {error}"))?,
                            ))
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                    fresh,
                ),
            };
            let (_, score, operation) = pipeline::run_try(&spec, layout.as_deref(), &split, &moves, &settings, &outputs, &home.brands(&spec))?;
            println!("{operation} → {}", outputs.svg.display());
            println!("  score {}", score.summary());
            Ok(())
        }
        Command::DefectsTable { json } => {
            // The rows as the built-in settings leave them.
            let search = Settings::load(None)?.search;
            if json {
                println!("{}", serde_json::to_string_pretty(&defects::table_json(&search)).map_err(|error| error.to_string())?);
            } else {
                print!("{}", defects::table_text(&search));
            }
            Ok(())
        }
        Command::Check { specs, placements, placements_only, layout, search, json, settings, home } => {
            if layout.is_some() && specs.len() != 1 {
                return Err("--layout goes with one spec".to_string());
            }
            let mut loaded_settings = Settings::load(settings.as_deref())?;
            loaded_settings.render.node_types = Home::locate(home.as_deref())?.node_types(None)?;
            let mut reports = Vec::new();
            for spec in &specs {
                let report = check::run_check(&check::CheckRequest {
                    spec_file: spec,
                    settings: &loaded_settings,
                    placements,
                    placements_only,
                    layout: layout.as_deref(),
                    search,
                })?;
                if !json {
                    println!(
                        "{}: {}, valid placements {} of {}",
                        report.spec,
                        if report.failures.is_empty() { "ok" } else { "FAILED" },
                        report.valid_placements,
                        report.placements
                    );
                    for failure in &report.failures {
                        println!("  {failure}");
                    }
                }
                reports.push(report);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&reports).map_err(|error| error.to_string())?);
            }
            match reports.iter().map(|report| report.failures.len()).sum::<usize>() {
                0 => Ok(()),
                broken => Err(format!("{broken} broken invariants")),
            }
        }
        Command::Bench {
            specs,
            seeds,
            search,
            settings,
            json,
        } => {
            let mut loaded_settings = Settings::load(settings.as_deref())?;
            search.apply(&mut loaded_settings);
            let files: Vec<&Path> = specs.iter().map(PathBuf::as_path).collect();
            let rows = bench::run_bench(&files, &seeds, &loaded_settings)?;
            if let Some(json) = json {
                files::write_json(&json, &rows)?;
            }
            Ok(())
        }
    }
}

/// Draws a spec of a kind drawn at once and says so; false — the spec is of another kind and nothing is done.
fn draw_direct(
    spec: &Path,
    settings: &Settings,
    outputs: &pipeline::OutputNames,
    home: &Home,
    common: &CommonOptions,
) -> Result<bool, String> {
    let icons = home.brands(spec);
    let Some(geometry) = pipeline::run_direct(spec, settings, outputs, &icons, common.source_version.as_deref())?
    else {
        return Ok(false);
    };
    println!("{} → {}", spec.display(), outputs.svg.display());
    match &geometry.gantt {
        Some(_) => {
            let counts = gantt::Counts::of(&geometry);
            println!(
                "  gantt: {} works, {} milestones, {} rows, {} periods, no search",
                counts.works, counts.milestones, counts.rows, counts.periods
            );
        }
        None => println!("  sequence: {} nodes, {} steps, no search", geometry.nodes.len(), geometry.edges.len()),
    }
    Ok(true)
}

fn prepare_output(folder: Option<&Path>) -> Result<(), String> {
    match folder {
        Some(folder) => std::fs::create_dir_all(folder)
            .map_err(|error| format!("{}: {error}", folder.display())),
        None => Ok(()),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}
