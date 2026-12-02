//! Genetic — architecture diagram engine: genetic layout search over slots measured in rails, geometry and SVG.
//!
//! A spec of the kind sequence skips the search: spec (spec) → geometry (sequence) → SVG (svg).
//! Stages: spec (spec) → graph (graph) → layout search (evolution: placement, mutations;
//! each candidate is evaluated in evaluation: slots, router, labels, score) → compaction (compaction) →
//! pixel geometry (geometry) → SVG (svg; its relations in lines, its style sheet in styles; the draw.io diagram it may
//! carry in drawio). File formats — files. Node types, their icons and brands live in the engine folder (project). The
//! engine knows nothing about where diagrams live or how they link: links, icons and texts come in the spec and settings.
mod placement;
mod routing;
mod drawing;
mod kinds;
mod commands;
mod blocks;
mod cascade;
mod content;
mod flows;
mod genes;
mod picture;
mod pixels;
mod graph;
mod grid;
mod hashing;
mod looks;
mod notes;
mod slots;
mod hints;
mod parallel;
mod project;
mod random;
mod contract;
mod score;
mod settings;
mod shapes;
mod sizes;
mod spec;
mod stats;
mod text;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use project::Home;
use commands::pipeline::{LayoutRequest, OutputNames, run_layout, run_redraw};
use settings::Settings;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Genetic draws architecture diagrams: a JSON spec in, an SVG picture out.
///
/// Write a spec and run `genetic draw <spec>` after every edit. Each run checks the spec, prints its errors, warnings
/// and advice, and draws <name>.svg. The picture carries its spec and its layout: a later run keeps the layout while it
/// still fits the spec, and searches anew only when it does not. `genetic spec <picture>` takes the spec back out.
///
/// Settings of a project lie beside its diagrams: genetic.toml (legend title, default style, node types), brands/
/// (brand icons), pictures/ (node pictures).
#[derive(Parser)]
#[command(name = "genetic", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Draws diagrams: run it after every edit of a spec.
    ///
    /// Checks each spec, prints its errors, warnings and advice, and writes <name>.svg. While the layout of the picture
    /// already there fits the spec, the picture is drawn from it at once; a search runs only when it no longer fits, or
    /// with --relayout. A sequence and a Gantt chart are always drawn at once.
    ///
    /// Several specs by a mask: `genetic draw diagrams/*.json`. A file that is not a spec is skipped; a spec that fails
    /// is named and the rest go on.
    ///
    /// Settings beside the diagrams: genetic.toml, brands/, pictures/.
    Draw(DrawArgs),
    /// Draws the diagram again from the layout its picture <name>.svg carries, no search: after editing texts, links,
    /// types or icons. A sequence and a Gantt chart have no layout: they are drawn anew from the spec.
    #[command(hide = true)]
    Redraw {
        spec: PathBuf,
        /// For debugging: the layout given explicitly, a picture or a layout JSON, in place of the picture already
        /// there. A sequence and a Gantt chart take none.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Write the exact score here: total and terms, for scripts that compare layouts.
        #[arg(long)]
        json: Option<PathBuf>,
        /// The picture also carries a draw.io diagram: opened in draw.io, it is an editable diagram.
        #[arg(long)]
        drawio: bool,
        #[command(flatten)]
        common: CommonOptions,
    },
    /// Takes the spec back out of a picture drawn by Genetic, word for word.
    Spec {
        /// Picture <name>.svg drawn by Genetic.
        picture: PathBuf,
        /// Write the spec into this file; without it the spec goes to the standard output.
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,
    },
    /// Prints the table of every attribute and the kinds of elements that have it, as the author guide shows it.
    #[command(hide = true)]
    Attributes,
    /// Takes the layout back out of a picture as JSON, for debugging and for tools that read layouts.
    #[command(hide = true)]
    Layout {
        /// Picture <name>.svg drawn by Genetic from a search; a sequence and a Gantt chart carry no layout.
        picture: PathBuf,
        /// Write the layout into this file; without it the layout goes to the standard output.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Also the routes of the placement laid afresh on this spec, as `redraw` lays them: the field `routing`, for
        /// the tools that read routes. The layout of a picture keeps the placement alone.
        #[arg(long, value_name = "SPEC")]
        routes: Option<PathBuf>,
        #[arg(long)]
        settings: Option<PathBuf>,
        /// Engine folder with node.types.toml and assets/; defaults to the one found from the binary upwards.
        #[arg(long)]
        home: Option<PathBuf>,
    },
    /// One move applied to a ready layout, no search: for debugging moves.
    #[command(hide = true)]
    Try {
        spec: PathBuf,
        /// The layout with its routes, a picture or a layout JSON. Without it the move starts from the initial
        /// placement of the settings' search seed, 1 by default, with no fan split. The picture of the child carries the
        /// child's layout.
        #[arg(long)]
        layout: Option<PathBuf>,
        /// Split this fan before the move; repeat for several fans.
        #[arg(long)]
        split: Vec<String>,
        /// Put a node into a slot: id=row,column; repeat for several nodes.
        #[arg(long)]
        put: Vec<String>,
        /// Search move by name; its targets (node, relation, fan or container ids) follow in --target.
        /// `move-unit` takes the unit kind — node, fan or container — then its id, then for a node the goals: slots
        /// or trade.
        /// `reroute` without targets routes every relation anew; with targets the first one is the restriction —
        /// edges, near, sides, other-port, swap-ports, chain-ports, fan-side, rails+ or rails- — and the second
        /// its relation, fan or node; swap-ports takes two relations, or none: every two lines of one side that meet;
        /// chain-ports takes none: every band chain off one level, a band on the port level with the other, and the
        /// whole chain on each level its bands stand on. `compaction` takes none: the children of one round of the pass
        /// after the search. `flow` takes none: the obvious moves of the flow on the layout.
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
    #[command(hide = true)]
    DefectsTable {
        /// Print the table as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Self-check of the engine on specs: invariants of the placement, the routes, the score and the moves, and that
    /// the content of every node stands whole inside it. A sequence is checked for its content alone.
    #[command(hide = true)]
    Check {
        specs: Vec<PathBuf>,
        /// Number of initial placements to build, seeds from 1.
        #[arg(long, default_value = "39")]
        placements: u32,
        /// A layout of the single spec, a picture or a layout JSON: its defects must add up to its score.
        #[arg(long)]
        layout: Option<PathBuf>,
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
    #[command(hide = true)]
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

/// The options of `draw` shared with the commands for the development of the engine and kept for its tools: hidden
/// from the help of `draw`, they work as ever.
const DRAW_HIDDEN_OPTIONS: [&str; 6] = ["settings", "home", "node_types", "seed", "evaluations", "threads"];

#[derive(Args)]
struct DrawArgs {
    /// Spec files; a mask of the shell names several.
    #[arg(required = true)]
    specs: Vec<PathBuf>,
    #[command(flatten)]
    common: CommonOptions,
    #[command(flatten)]
    search: SearchOptions,
    /// Search report folder: index.html and snapshots of improvements.
    #[arg(long, hide = true)]
    trace: Option<PathBuf>,
    /// Do not print search progress.
    #[arg(long, hide = true)]
    quiet: bool,
    /// Print search progress even when the error output is not a terminal; --quiet wins.
    #[arg(long, hide = true)]
    progress: bool,
    /// Search for a new arrangement, not starting from the layout of the picture already there.
    #[arg(long, conflicts_with = "layout")]
    relayout: bool,
    /// For debugging: the previous layout given explicitly, a picture or a layout JSON, in place of the picture
    /// already there.
    #[arg(long, hide = true)]
    layout: Option<PathBuf>,
    /// The picture also carries a draw.io diagram: opened in draw.io, it is an editable diagram.
    #[arg(long)]
    drawio: bool,
    /// Overwrite a picture in place that was last saved by draw.io.
    #[arg(long)]
    force: bool,
    /// Draw at once: one layout built by rules, no search. For diagrams made on the fly.
    #[arg(long, conflicts_with = "layout")]
    quick: bool,
}

#[derive(Args)]
struct CommonOptions {
    /// TOML settings file on top of the built-in one.
    #[arg(long)]
    settings: Option<PathBuf>,
    /// Output folder; defaults to the spec's folder.
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    /// Diagram name in file names, for one spec; defaults to the spec name without -spec and .json.
    #[arg(long)]
    name: Option<String>,
    /// Engine folder with node.types.toml and assets/; defaults to the one found from the binary upwards.
    #[arg(long)]
    home: Option<PathBuf>,
    /// TOML file with node types on top of node.types.toml: only named fields are merged.
    #[arg(long)]
    node_types: Option<PathBuf>,
}

#[derive(Args)]
struct SearchOptions {
    /// Search seed.
    #[arg(long)]
    seed: Option<u32>,
    /// Time limit of a search: CPU time of all threads together, seconds. The search then stops on time, and its
    /// result depends on the machine's speed and load.
    #[arg(long, value_name = "SECONDS")]
    timeout: Option<f64>,
    /// Evaluation limit; without a time limit the result does not depend on the machine's speed and load.
    #[arg(long)]
    evaluations: Option<usize>,
    /// Thread count; defaults to half of the cores.
    #[arg(long)]
    threads: Option<usize>,
}

impl CommonOptions {
    /// Settings on top of the built-in ones and node types from the engine folder, with the project's over them —
    /// found beside the picture, then beside the spec — the caller's files over those, and the types of the spec
    /// over all.
    fn load(&self, spec: &Path) -> Result<Settings, String> {
        let home = Home::locate(self.home.as_deref())?;
        let spec_folder = spec.parent().unwrap_or(Path::new(""));
        let project = project::Project::find(&home, self.out.as_deref().unwrap_or(spec_folder), spec_folder)?;
        let mut settings = Settings::load_over(project.settings(), self.settings.as_deref())?;
        settings.book = home.book(project.types(), self.node_types.as_deref())?;
        settings.render.node_types = settings.book.node_types(&[])?;
        settings.project = project;
        with_spec_types(&mut settings, spec)?;
        Ok(settings)
    }
}

/// The last resort of `genetic check` under `title`: each kind with its count and its first example.
fn print_last_resort(title: &str, last_resort: &commands::check::LastResorts) {
    if last_resort.is_empty() {
        return;
    }
    println!("{title}");
    for (kind, last) in last_resort {
        println!("    {kind}: {}, as {}", last.count, last.example);
    }
}

/// The types of the spec over the node types of the settings; their warnings are printed.
fn with_spec_types(settings: &mut Settings, spec: &Path) -> Result<(), String> {
    for warning in cascade::with_spec(settings, spec).map_err(|error| format!("{}: {error}", spec.display()))? {
        crate::notes::say(format!("warning: {warning}"));
    }
    Ok(())
}

impl SearchOptions {
    fn apply(&self, settings: &mut Settings) {
        if let Some(seed) = self.seed {
            settings.search.random_seed = seed;
        }
        if let Some(timeout) = self.timeout {
            settings.search.stop_by = settings::StopBy::Time;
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

impl DrawArgs {
    /// Every spec in turn: a file that is not a spec is skipped, a spec that fails is named and the run goes on. Exit
    /// code 1 when any spec failed; with several files a summary line closes the output.
    fn run(self) -> ExitCode {
        let several = self.specs.len() > 1;
        let single = [("--name", self.common.name.is_some()), ("--layout", self.layout.is_some()), ("--trace", self.trace.is_some())];
        if let Some((option, _)) = single.iter().find(|(_, given)| several && *given) {
            eprintln!("ERROR: {option} names one output: give one spec");
            return ExitCode::FAILURE;
        }
        // Progress is for a person at a terminal; a script or an agent reads the result lines alone.
        let quiet = self.quiet || !(self.progress || std::io::stderr().is_terminal());
        let (mut drawn, mut unsearched, mut failed, mut skipped) = (0, 0, 0, 0);
        for spec in &self.specs {
            let outcome = match is_spec(spec) {
                Ok(false) => {
                    eprintln!("{}: skipped: not a spec", spec.display());
                    skipped += 1;
                    continue;
                }
                Ok(true) => {
                    // The messages of a spec stand under its result line, or above the error that stopped it.
                    crate::notes::hold();
                    self.draw(spec, quiet)
                }
                Err(error) => Err(error),
            };
            crate::notes::release();
            match outcome {
                Ok(searched) => {
                    drawn += 1;
                    unsearched += usize::from(!searched);
                }
                // Errors of reading a spec name its file already.
                Err(error) if several && !error.starts_with(&format!("{}:", spec.display())) => {
                    eprintln!("ERROR: {}: {error}", spec.display());
                    failed += 1;
                }
                Err(error) => {
                    eprintln!("ERROR: {error}");
                    failed += 1;
                }
            }
        }
        if several {
            println!("{drawn} drawn ({unsearched} without a search), {failed} failed, {skipped} skipped");
        }
        if failed > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
    }

    /// Draws one spec and prints its result lines, then gives its advice; true — a search ran.
    fn draw(&self, spec: &Path, quiet: bool) -> Result<bool, String> {
        let mut settings = self.common.load(spec)?;
        settings.drawio = self.drawio || settings.project.drawio();
        self.search.apply(&mut settings);
        settings.quick.on = self.quick;
        let searched = self.draw_picture(spec, &settings, quiet)?;
        give_advice(spec, &settings)?;
        Ok(searched)
    }

    /// Draws one spec and prints its result lines; true — a search ran.
    fn draw_picture(&self, spec: &Path, settings: &Settings, quiet: bool) -> Result<bool, String> {
        prepare_output(self.common.out.as_deref())?;
        if let Some(trace) = &self.trace {
            prepare_output(Some(trace))?;
        }
        let outputs = OutputNames::new(spec, self.common.out.as_deref(), self.common.name.as_deref());
        if !self.force && saved_by_drawio(&outputs.svg) {
            return Err(format!("{}: edited in draw.io; --force overwrites it with the drawing of the spec", outputs.svg.display()));
        }
        if draw_direct(spec, settings, &outputs)? {
            return Ok(false);
        }
        let request = LayoutRequest {
            spec_file: spec,
            settings,
            outputs,
            icons: settings.project.icons(),
            quiet,
            trace_folder: self.trace.as_deref(),
            layout_file: self.layout.as_deref(),
            relayout: self.relayout,
        };
        let outcome = match run_layout(&request)? {
            commands::pipeline::Drawn::Kept(score) => {
                println!("{} → {}", spec.display(), request.outputs.svg.display());
                println!("  layout fits, no search");
                println!("  score {}", score.summary());
                return Ok(false);
            }
            commands::pipeline::Drawn::Searched(outcome) => outcome,
        };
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
            stats.stopped_because.as_ref().map(|reason| format!("; stopped: {reason}")).unwrap_or_default()
        );
        Ok(true)
    }
}

/// The picture in place was last saved by draw.io: its edits would be lost to a draw. A file that is not there or
/// cannot be read is not.
/// Says the advice of a spec: about the project's part laid over it, then about the spec itself.
fn give_advice(spec: &Path, settings: &Settings) -> Result<(), String> {
    let (loaded, brands) = commands::pipeline::project_spec(spec, settings)?;
    for advice in brands.into_iter().chain(commands::messages::advice(&loaded.spec)) {
        crate::notes::say(format!("advice: {advice}"));
    }
    Ok(())
}

fn saved_by_drawio(picture: &Path) -> bool {
    std::fs::read_to_string(picture).is_ok_and(|svg| drawing::drawio::saved_by_drawio(&svg))
}

/// The error of a picture that carries no spec or no layout: `what` names it. A block draw.io saved compressed carries
/// them unread, and the message says how to save it so they can be read.
fn carries_none(picture: &Path, svg: &str, what: &str) -> String {
    let compressed = match drawing::drawio::compressed(svg) {
        true => "; saved compressed by draw.io: turn off File › Properties › Compressed and save again",
        false => "",
    };
    format!("{}: the picture carries no {what} — draw it again{compressed}", picture.display())
}

/// A file is a spec when it reads as JSON with a top-level `nodes`; a file that cannot be read is an error.
fn is_spec(file: &Path) -> Result<bool, String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|value| value.get("nodes").is_some()))
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Draw(_) => unreachable!("draw runs on its own"),
        Command::Redraw {
            spec,
            layout,
            json,
            drawio,
            common,
        } => {
            let mut settings = common.load(&spec)?;
            settings.drawio = drawio || settings.project.drawio();
            prepare_output(common.out.as_deref())?;
            let outputs = OutputNames::new(&spec, common.out.as_deref(), common.name.as_deref());
            if draw_direct(&spec, &settings, &outputs)? {
                return Ok(());
            }
            let found = commands::pipeline::found_layout(layout.as_deref(), &outputs)?.ok_or_else(|| {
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
                &settings.project.icons(),
            )?;
            println!("{} → {}", layout.display(), outputs.svg.display());
            println!("  score {}", score.summary());
            // The advice of draw: the tools that score layouts with redraw read it too, a hidden fan label above all.
            give_advice(&spec, &settings)?;
            if let Some(json) = json {
                let parts: serde_json::Map<String, serde_json::Value> = score
                    .parts
                    .iter()
                    .map(|(name, value)| (name.to_string(), serde_json::json!(value)))
                    .collect();
                commands::files::write_json(&json, &serde_json::json!({"total": score.total, "parts": parts}))?;
            }
            Ok(())
        }
        Command::Attributes => {
            print!("{}", cascade::attributes_table());
            Ok(())
        }
        Command::Spec { picture, out } => {
            let svg = std::fs::read_to_string(&picture).map_err(|error| format!("{}: {error}", picture.display()))?;
            let text = commands::files::spec_in(&svg).ok_or_else(|| carries_none(&picture, &svg, "spec"))?;
            match out {
                Some(out) => std::fs::write(&out, text).map_err(|error| format!("{}: {error}", out.display()))?,
                None => print!("{text}"),
            }
            Ok(())
        }
        Command::Layout { picture, out, routes, settings, home } => {
            let svg = std::fs::read_to_string(&picture).map_err(|error| format!("{}: {error}", picture.display()))?;
            let text = commands::files::layout_in(&svg).ok_or_else(|| carries_none(&picture, &svg, "layout"))?;
            // Every field as the picture carries it, pretty: a person reads and edits it, --layout takes it back.
            let mut value: serde_json::Value =
                serde_json::from_str(&text).map_err(|error| format!("{}: {error}", picture.display()))?;
            if let Some(spec) = routes {
                let common = CommonOptions { settings, out: None, name: None, home, node_types: None };
                let record = commands::pipeline::laid_routes(&spec, &picture, &common.load(&spec)?)?;
                value["routing"] = serde_json::to_value(record).map_err(|error| error.to_string())?;
            }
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
            let settings = common.load(&spec)?;
            prepare_output(common.out.as_deref())?;
            let outputs = OutputNames::new(&spec, common.out.as_deref(), common.name.as_deref());
            let moves = match op {
                _ if defects => commands::dev::TryMove::Defects(variant),
                Some(op) => commands::dev::TryMove::Op(op, target, variant),
                None => commands::dev::TryMove::Put(
                    put.iter()
                        .map(|item| {
                            let (id, slot) = item.split_once('=').ok_or_else(|| format!("--put {item}: id=row,column"))?;
                            let (row, column) = slot.split_once(',').ok_or_else(|| format!("--put {item}: id=row,column"))?;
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
            let (_, score, operation) = commands::dev::run_try(&spec, layout.as_deref(), &split, &moves, &settings, &outputs, &settings.project.icons())?;
            println!("{operation} → {}", outputs.svg.display());
            println!("  score {}", score.summary());
            Ok(())
        }
        Command::DefectsTable { json } => {
            // The rows as the built-in settings leave them.
            let search = Settings::load(None)?.search;
            if json {
                println!("{}", serde_json::to_string_pretty(&commands::dev::defects_table_json(&search)).map_err(|error| error.to_string())?);
            } else {
                print!("{}", commands::dev::defects_table_text(&search));
            }
            Ok(())
        }
        Command::Check { specs, placements, layout, search, json, settings, home } => {
            if layout.is_some() && specs.len() != 1 {
                return Err("--layout goes with one spec".to_string());
            }
            let mut loaded_settings = Settings::load(settings.as_deref())?;
            let home = Home::locate(home.as_deref())?;
            loaded_settings.render.node_types = home.node_types(None)?;
            let mut reports = Vec::new();
            for spec in &specs {
                let mut spec_settings = loaded_settings.clone();
                // The brands of the project beside the spec: an icon takes room from the name.
                let spec_folder = spec.parent().unwrap_or(Path::new(""));
                spec_settings.project = project::Project::find(&home, spec_folder, spec_folder)?;
                spec_settings.book = home.book(spec_settings.project.types(), None)?;
                with_spec_types(&mut spec_settings, spec)?;
                let report = commands::check::run_check(&commands::check::CheckRequest {
                    spec_file: spec,
                    settings: &spec_settings,
                    placements,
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
                    print_last_resort("  last resort, no defect:", &report.last_resort);
                }
                reports.push(report);
            }
            if !json && reports.len() > 1 {
                let mut total = commands::check::LastResorts::new();
                for report in &reports {
                    for (kind, last) in &report.last_resort {
                        commands::check::add_last_resort(&mut total, kind, last.count, || format!("{}, {}", report.spec, last.example));
                    }
                }
                print_last_resort(&format!("last resort over the {} specs, no defect:", reports.len()), &total);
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
            // The settings `draw` loads for a spec: the project's beside it, the node types of the engine folder and
            // of the spec, the caller's file over them.
            let common = CommonOptions { settings, out: None, name: None, home: None, node_types: None };
            let mut runs = Vec::new();
            for spec in &specs {
                let mut spec_settings = common.load(spec)?;
                search.apply(&mut spec_settings);
                runs.push((spec.as_path(), spec_settings));
            }
            let rows = commands::dev::run_bench(&runs, &seeds)?;
            if let Some(json) = json {
                commands::files::write_json(&json, &rows)?;
            }
            Ok(())
        }
    }
}

/// Draws a spec of a kind drawn at once and says so; false — the spec is of another kind and nothing is done.
fn draw_direct(
    spec: &Path,
    settings: &Settings,
    outputs: &commands::pipeline::OutputNames,
) -> Result<bool, String> {
    let icons = settings.project.icons();
    let Some(geometry) = commands::pipeline::run_direct(spec, settings, outputs, &icons)?
    else {
        return Ok(false);
    };
    println!("{} → {}", spec.display(), outputs.svg.display());
    match &geometry.gantt {
        Some(_) => {
            let counts = kinds::gantt::Counts::of(&geometry);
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

/// The command line, with the options of `draw` for the development of the engine hidden from its help.
fn parse() -> Cli {
    let command = Cli::command().mut_subcommand("draw", |draw| {
        DRAW_HIDDEN_OPTIONS.iter().fold(draw, |draw, option| draw.mut_arg(*option, |arg| arg.hide(true)))
    });
    Cli::from_arg_matches(&command.get_matches()).unwrap_or_else(|error| error.exit())
}

fn main() -> ExitCode {
    match parse().command {
        Command::Draw(draw) => draw.run(),
        command => match run(command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("ERROR: {error}");
                ExitCode::FAILURE
            }
        },
    }
}
