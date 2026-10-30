//! End-to-end diagram path: spec → layout → compaction → geometry → SVG, and its parts for the commands.
//! A sequence takes a short path of its own: spec → geometry → SVG.

use crate::compaction::compact_layout;
use crate::evaluation::{EvaluationContext, EvaluationSummary, evaluate};
use crate::evolution::{SearchOutcome, search_layout};
use crate::files::{
    GeometryFile, LAYOUT_FORMAT_VERSION, LayoutFile, ScoreRecord, layout_line, read_json, read_layout,
    read_layout_carried,
};
use crate::genes::Genes;
use crate::geometry::build_geometry;
use crate::graph::DiagramGraph;
use crate::icons::IconFolder;
use crate::previous;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::spec::{LoadedSpec, load_spec};
use crate::svg::render_svg;
use std::path::{Path, PathBuf};

/// Where and under which name to write the picture.
pub struct OutputNames {
    /// The layout file `<name>-layout.json` of an engine that wrote the layout beside the picture: read once when the
    /// picture carries no layout, never written.
    pub old_layout: PathBuf,
    pub svg: PathBuf,
}

impl OutputNames {
    /// `<folder>/<name>.svg`, and the old `<name>-layout.json` beside it. The default name is the spec name without
    /// `-spec` and `.json`.
    pub fn new(spec_file: &Path, output_folder: Option<&Path>, name: Option<&str>) -> OutputNames {
        let default_name = spec_file
            .file_name()
            .and_then(|file| file.to_str())
            .unwrap_or("diagram")
            .trim_end_matches(".json")
            .trim_end_matches("-spec")
            .to_string();
        let name = name.map(str::to_string).unwrap_or(default_name);
        let folder = output_folder.map(Path::to_path_buf).unwrap_or_else(|| {
            spec_file
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
        });
        OutputNames {
            old_layout: folder.join(format!("{name}-layout.json")),
            svg: folder.join(format!("{name}.svg")),
        }
    }
}

pub struct LayoutRequest<'a> {
    pub spec_file: &'a Path,
    pub settings: &'a Settings,
    pub outputs: OutputNames,
    pub icons: IconFolder,
    pub quiet: bool,
    /// Source version label from the caller.
    pub source_version: Option<&'a str>,
    /// Search report folder, or None.
    pub trace_folder: Option<&'a Path>,
    /// The previous layout given explicitly, a picture or a layout JSON; without it — the layout the target picture
    /// carries. Carried onto the spec, it becomes one of the search lineages.
    pub layout_file: Option<&'a Path>,
    /// No previous layout: a new arrangement.
    pub fresh: bool,
}

/// A layout found for a drawing: the layout, the text a picture carried word for word, and the file it came from.
pub struct FoundLayout {
    pub layout: LayoutFile,
    pub carried: Option<String>,
    pub file: PathBuf,
}

/// The layout of a drawing: the one given; else the one the target picture carries; else an old layout file beside
/// it, read with a note — the picture carries the layout from then on. None — there is none of them.
pub fn found_layout(given: Option<&Path>, outputs: &OutputNames) -> Result<Option<FoundLayout>, String> {
    let pictured = || -> Result<Option<FoundLayout>, String> {
        if !outputs.svg.exists() {
            return Ok(None);
        }
        let file = &outputs.svg;
        let svg = std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
        let Some(carried) = crate::svg::layout_in(&svg) else { return Ok(None) };
        let layout = serde_json::from_str(&carried).map_err(|error| format!("{}: {error}", file.display()))?;
        Ok(Some(FoundLayout { layout, carried: Some(carried), file: file.clone() }))
    };
    if let Some(file) = given {
        // A caller written before the layout moved into the picture still names the old file beside it; the engine no
        // longer writes that file, so once the picture is drawn the file is older than the picture. A file written
        // or edited after the picture is meant: it wins.
        if same_file(file, &outputs.old_layout) && older(file, &outputs.svg) {
            if let Some(found) = pictured()? {
                eprintln!("  note: {} is older than {}: the layout of the picture is taken", file.display(), found.file.display());
                return Ok(Some(found));
            }
        }
        let (layout, carried) = read_layout_carried(file)?;
        return Ok(Some(FoundLayout { layout, carried, file: file.to_path_buf() }));
    }
    if let Some(found) = pictured()? {
        return Ok(Some(found));
    }
    if outputs.old_layout.exists() {
        let file = &outputs.old_layout;
        let layout = read_json(file)?;
        eprintln!("  note: the layout of {} — an old layout file; the picture carries it from now on", file.display());
        return Ok(Some(FoundLayout { layout, carried: None, file: file.clone() }));
    }
    Ok(None)
}

/// The first file was last changed before the second; false when either time is unknown.
fn older(first: &Path, second: &Path) -> bool {
    let changed = |file: &Path| std::fs::metadata(file).and_then(|data| data.modified()).ok();
    matches!((changed(first), changed(second)), (Some(first), Some(second)) if first < second)
}

/// Two paths of one file; a path that does not exist is the same only as itself.
fn same_file(first: &Path, second: &Path) -> bool {
    match (first.canonicalize(), second.canonicalize()) {
        (Ok(first), Ok(second)) => first == second,
        _ => first == second,
    }
}

pub(crate) fn prepared(
    spec_file: &Path,
    settings: &Settings,
) -> Result<(LoadedSpec, DiagramGraph, RailSizes), String> {
    let loaded = load_spec(spec_file)?;
    loaded.spec.refuse_direct(spec_file)?;
    // The texts decide how many cells a node takes; the graph gives the search a cell for each of them.
    let sizes = RailSizes::new(&loaded.spec, &settings.sizes);
    let mut graph = DiagramGraph::with_spans(&loaded.spec, &sizes.node_span)?;
    if settings.routing.strict_one_way {
        graph.keep_one_way_strict_fans();
    }
    if settings.routing.strict_sides {
        graph.join_strict_fans();
    }
    for warning in crate::fans::suppressed_label_warnings(&graph) {
        eprintln!("  warning: {warning}");
    }
    warn_too_long(&sizes, settings);
    Ok((loaded, graph, sizes))
}

/// Warnings about the texts that do not fit a node of the widest width, and the advice about long tables.
fn warn_too_long(sizes: &RailSizes, settings: &Settings) {
    for (what, nodes, advice) in [
        ("description is cut", &sizes.too_long.descriptions, "shorten the description or the name"),
        ("name is cut", &sizes.too_long.names, "shorten the name"),
        ("technology does not fit", &sizes.too_long.technologies, "shorten the technology"),
        ("cells of the table are cut", &sizes.too_long.tables, "shorten the cells of the widest column"),
    ] {
        if !nodes.is_empty() {
            eprintln!(
                "  warning: {what} in a node {} px wide: {} — {advice}",
                sizes.node_width_pixels,
                nodes.join(", ")
            );
        }
    }
    if !sizes.too_long.long_tables.is_empty() {
        eprintln!(
            "  advice: a table of more than {} rows makes a tall node: {} — shorten the table",
            settings.sizes.table_rows_advice,
            sizes.too_long.long_tables.join(", ")
        );
    }
}

/// A spec of a kind drawn at once — a sequence or a Gantt chart: its geometry, then the picture. No search, no layout file — `draw`
/// and `redraw` are one command for it. None — the spec is of another kind and nothing is written.
pub fn run_direct(
    spec_file: &Path,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
    source_version: Option<&str>,
) -> Result<Option<GeometryFile>, String> {
    let loaded = load_spec(spec_file)?;
    if !loaded.spec.is_direct() {
        return Ok(None);
    }
    if loaded.spec.is_gantt() {
        icons.check_pictures(&loaded.spec)?;
        let (mut geometry, warnings) = crate::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, settings, crate::gantt::today_utc())?;
        for warning in warnings {
            eprintln!("  warning: {warning}");
        }
        for hint in crate::gantt::stale_hints(&loaded.spec, crate::gantt::today_utc()) {
            eprintln!("  hint: {hint}");
        }
        geometry.source_version = source_version.map(str::to_string);
        geometry.spec_text = Some(loaded.text.clone());
        std::fs::write(&outputs.svg, render_svg(&geometry, icons, &settings.render, &settings.sequence))
            .map_err(|error| format!("{}: {error}", outputs.svg.display()))?;
        return Ok(Some(geometry));
    }
    icons.check_pictures(&loaded.spec)?;
    let sizes = crate::sequence::sequence_sizes(&loaded.spec, settings);
    warn_too_long(&sizes, settings);
    for warning in crate::sequence::activation_warnings(&loaded.spec) {
        eprintln!("  warning: {warning}");
    }
    let mut geometry = crate::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, settings)?;
    for warning in crate::sequence::label_warnings(&geometry, &settings.sequence) {
        eprintln!("  warning: {warning}");
    }
    geometry.source_version = source_version.map(str::to_string);
    geometry.spec_text = Some(loaded.text.clone());
    std::fs::write(&outputs.svg, render_svg(&geometry, icons, &settings.render, &settings.sequence))
        .map_err(|error| format!("{}: {error}", outputs.svg.display()))?;
    Ok(Some(geometry))
}

/// Geometry from genes: evaluation, compaction, pixels.
pub(crate) fn geometry_of(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Genes,
    routes_of: Option<&EvaluationSummary>,
) -> Result<(GeometryFile, crate::score::Score), String> {
    let context = EvaluationContext::new(graph, sizes, settings);
    let evaluation = evaluate(&context, genes, routes_of);
    for &edge in &evaluation.failed_edges {
        eprintln!(
            "  relation {} is not routed: move nodes apart or simplify the diagram",
            graph.edges[edge].id
        );
    }
    for missing in &evaluation.labels.missing {
        eprintln!(
            "  no room for label \"{}\": the label is not drawn",
            missing.text
        );
    }
    // Debugging: where each fan's shared label sits — relations of the fan under it, routed relations of the fan.
    if std::env::var_os("GENETIC_FAN_LABELS").is_some() {
        for (index, fan) in graph.fans.iter().enumerate() {
            if !crate::fans::has_shared_label(graph, index) {
                continue;
            }
            let placed = evaluation.labels.placed.iter().find(|placed| placed.fan == Some(index));
            let place = match placed.map(|placed| placed.fan_cover) {
                Some(Some((under, routed))) if under == routed => format!("root {under}/{routed}"),
                Some(Some((1, routed))) => format!("leaf 1/{routed}"),
                Some(Some((under, routed))) => format!("spine {under}/{routed}"),
                Some(None) => "no root: several sides of the shared node or a split fan".to_string(),
                None => "no shared label: no trunk or no room".to_string(),
            };
            eprintln!("  fan label {} [{}]: {place}", graph.nodes[fan.common_node].id, fan.edges.len());
        }
    }
    let compacted = compact_layout(graph, genes, &evaluation, sizes, &settings.compaction);
    let geometry = build_geometry(
        &loaded.spec,
        &loaded.spec_hash,
        graph,
        &compacted,
        sizes,
        &settings.render,
    )?;
    Ok((geometry, evaluation.score))
}

/// Geometry and SVG from genes: the geometry with the source version, then the markup that carries the spec and the
/// layout, one line of JSON.
#[allow(clippy::too_many_arguments)]
fn draw(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Genes,
    outputs: &OutputNames,
    icons: &IconFolder,
    source_version: Option<&str>,
    routes_of: Option<&EvaluationSummary>,
    layout_text: String,
) -> Result<(GeometryFile, crate::score::Score), String> {
    let (mut geometry, score) = geometry_of(loaded, graph, sizes, settings, genes, routes_of)?;
    geometry.source_version = source_version.map(str::to_string);
    geometry.spec_text = Some(loaded.text.clone());
    geometry.layout_text = Some(layout_text);
    std::fs::write(&outputs.svg, render_svg(&geometry, icons, &settings.render, &settings.sequence))
        .map_err(|error| format!("{}: {error}", outputs.svg.display()))?;
    Ok((geometry, score))
}

fn score_record(outcome_score: &crate::score::Score) -> ScoreRecord {
    ScoreRecord {
        total: outcome_score.total,
        parts: outcome_score
            .parts
            .iter()
            .map(|(name, value)| (name.to_string(), serde_json::json!(value)))
            .collect(),
    }
}

/// Previous layout carried onto the graph, or None with the reason in the log.
fn previous_genes(found: &FoundLayout, graph: &DiagramGraph, log: &mut dyn FnMut(&str)) -> Option<Genes> {
    let layout = &found.layout;
    log(&format!("previous layout: {}", found.file.display()));
    let Some(ids) = layout.ids.clone() else {
        log("previous layout has no node names: not carried over");
        return None;
    };
    match previous::adapt_layout(graph, layout, &ids) {
        Some(adapted) => {
            log(&format!(
                "previous layout carried over: {}",
                adapted.summary()
            ));
            let mut genes = adapted.genes;
            if genes.split_at_source.is_empty() {
                genes.split_at_source = layout.recorded_split(graph);
            }
            Some(genes)
        }
        None => {
            log("could not carry the previous layout onto the spec");
            None
        }
    }
}

/// The layout command: layout search, then SVG. Pixel geometry is built in memory: redraw draws the picture
/// from the layout, there is no separate geometry file.
pub fn run_layout(request: &LayoutRequest) -> Result<(SearchOutcome, GeometryFile), String> {
    let (loaded, graph, sizes) = prepared(request.spec_file, request.settings)?;
    request.icons.check_pictures(&loaded.spec)?;
    let context = EvaluationContext::new(&graph, &sizes, request.settings);
    let quiet = request.quiet;
    let mut log = |message: &str| {
        if !quiet {
            eprintln!("  {message}");
        }
    };
    // Read before the search: the picture written after it takes the place of the target picture.
    let found = match request.layout_file {
        _ if request.fresh => None,
        // An explicit file that is not there leaves the search without a previous layout, as before the picture
        // carried the layout.
        Some(file) if !file.exists() => {
            log(&format!("previous layout {} not found: a new arrangement", file.display()));
            None
        }
        given => found_layout(given, &request.outputs).unwrap_or_else(|error| {
            log(&format!("previous layout not read: {error}"));
            None
        }),
    };
    let previous = found.as_ref().and_then(|found| previous_genes(found, &graph, &mut log));
    let outcome = search_layout(&context, previous, &mut |message| {
        if !quiet {
            eprintln!("  {message}");
        }
    });
    let layout = LayoutFile {
        format_version: LAYOUT_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: loaded.layout_hash.clone(),
        source_version: request.source_version.map(str::to_string),
        random_seed: request.settings.search.random_seed,
        score: score_record(&outcome.best.summary.score),
        stats: Some(outcome.stats.clone()),
        genes: graph.stored_genes(&outcome.best.genes),
        routing: Some(outcome.best.summary.routing_record(&graph)),
        ids: Some(previous::layout_ids(&graph, &outcome.best.genes)),
    };
    let (geometry, _) = draw(
        &loaded,
        &graph,
        &sizes,
        request.settings,
        &outcome.best.genes,
        &request.outputs,
        &request.icons,
        request.source_version,
        Some(&outcome.best.summary),
        layout_line(&layout)?,
    )?;
    if let Some(folder) = request.trace_folder {
        crate::trace::write_trace_report(
            folder,
            &loaded,
            &graph,
            &sizes,
            request.settings,
            &outcome,
            &request.icons,
        )?;
    }
    Ok((outcome, geometry))
}

/// A move for `try`: put nodes into cells, a search move by name with its targets, or the search's own choice — the
/// layout's defects and the moves that fit them. `Op` may keep only variants whose operation name is the given text
/// or starts with it and a space: one branch of the move.
pub enum TryMove {
    /// Nodes into cells; with `true` every relation is routed anew, not only those of the moved nodes.
    Put(Vec<(String, i32, i32)>, bool),
    Op(String, Vec<String>, Option<String>),
    /// The search's own choice; with a name `<row>|<move>` — the best child of that move for the heaviest defect of
    /// that table row, not the best child of all.
    Defects(Option<String>),
}

/// Search moves by name: `try --op` runs one of them on a layout.
pub const TRY_OPS: [&str; 6] = ["move-unit", "swap-containers", "flow-kind", "reroute", "place-fan", "compact"];

/// Units of `--op move-unit`, given as its first target; the node, fan or container follows as the second.
pub const TRY_UNITS: [&str; 4] = ["node", "fan", "container", "group"];

/// Restrictions of `--op reroute`, given as its first target; the relation, fan or node follows as the second.
pub const TRY_REROUTES: [&str; 7] = ["edges", "near", "sides", "fan-side", "rails+", "rails-", "orders"];

/// All variants of a search move by name on the genes; the parent summary gives routes to moves that need them.
fn op_variants(
    graph: &DiagramGraph,
    genes: &Genes,
    parent: &EvaluationSummary,
    op: &str,
    targets: &[String],
    settings: &Settings,
) -> Result<Vec<Genes>, String> {
    use crate::mutations as m;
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
        // The unit kind, then its id, then the goals of a node: `cells`, `trade`; without them — every goal.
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
                Some("cells") => m::Goals::Cells,
                Some("trade") => m::Goals::Trade,
                Some(_) => return Err("--op move-unit: the goals are cells or trade".to_string()),
            };
            m::move_unit(graph, genes, unit, goals, &mut random, limit)
        }
        "swap-containers" => m::swap_containers(graph, genes, container(0)?, container(1)?).into_iter().collect(),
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
        "reroute" => {
            let (edges, nodes);
            let restriction = match targets.first().map(String::as_str) {
                None => m::Reroute::Edges(&all_edges),
                Some("edges") => {
                    edges = [edge(1)?];
                    m::Reroute::Edges(&edges)
                }
                Some("near") => {
                    edges = [edge(1)?];
                    m::Reroute::Near(&edges)
                }
                Some("sides") => m::Reroute::Sides(edge(1)?),
                Some("fan-side") => m::Reroute::FanSide(fan(1)?),
                Some("rails+") => {
                    nodes = [node(1)?];
                    m::Reroute::AddRails(&nodes)
                }
                Some("rails-") => m::Reroute::DropRails,
                Some("orders") => m::Reroute::Orders,
                Some(_) => return Err(format!("--op reroute: the first target is one of {}", TRY_REROUTES.join(", "))),
            };
            m::reroute(graph, genes, parent, restriction, &mut random, &settings.search, limit)
        }
        "place-fan" => m::place_fan(graph, genes, fan(0)?, m::FanPlaces::All, &mut random, limit),
        // Without targets — every scope from every side, every unit. With targets: the scope, then the node of
        // `unit`, then the side; without a side — all four.
        "compact" => {
            let (chain, near) = (settings.search.compact_chain_depth, settings.search.compact_reroute_near);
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
                        None => (0..4).collect(),
                        Some(name) => vec![m::COMPACT_SIDES.iter().position(|side| side == name).ok_or_else(|| {
                            format!("--op compact: the side is one of {}", m::COMPACT_SIDES.join(", "))
                        })?],
                    };
                    sides.into_iter().flat_map(|side| m::compact_variants(graph, genes, scope, side, chain, near)).collect()
                }
            }
        }
        _ => return Err(format!("--op: one of {}", TRY_OPS.join(", "))),
    })
}

/// Scores of variants with the parent's routes, best first; printed with their operation names.
fn best_variant(
    context: &EvaluationContext,
    settings: &Settings,
    genes: &Genes,
    parent: &EvaluationSummary,
    variants: Vec<Genes>,
    variant: Option<&str>,
) -> Result<Genes, String> {
    let count = variants.len();
    let variants: Vec<Genes> = variants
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
    let mut scored: Vec<(f64, Genes)> = variants
        .into_iter()
        .map(|mut child| {
            if settings.search.clear_avoided_on_move {
                crate::mutations::drop_stale_avoided(genes, &mut child);
            }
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
    genes: &Genes,
    parent: &EvaluationSummary,
    only: Option<&str>,
) -> Result<Genes, String> {
    use crate::mutations as m;
    let search = &settings.search;
    let (defects, weights) = crate::defects::search_defects(graph, genes, &parent.score, search);
    let names = |ids: &[usize], of: &dyn Fn(usize) -> String| ids.iter().map(|&id| of(id)).collect::<Vec<_>>();
    // A defect for the report: its table row and culprits by id.
    let describe = |of: &Genes, defect: &crate::score::Defect| {
        serde_json::json!({
            "kind": defect.kind.name(),
            "row": crate::defects::row_of(graph, of, defect).name(),
            "penalty": defect.penalty,
            "weight": search.defect_weight(defect.kind.name()),
            "nodes": names(&defect.nodes, &|node| graph.nodes[node].id.clone()),
            "edges": names(&defect.edges, &|edge| graph.edges[edge].id.clone()),
            "containers": names(&defect.containers, &|container| graph.containers[container].id.clone()),
            "fan": defect.fan.map(|fan| graph.fans[fan].id.clone()),
        })
    };
    // Every defect of the layout in the order the search ranks them; the first `considered` are those it chooses from.
    let (ranked, _) = crate::defects::search_defects(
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
    let mut best: Option<(f64, Genes)> = None;
    let mut rows_seen: Vec<String> = Vec::new();
    for (defect, weight) in defects.iter().zip(&weights) {
        let row = crate::defects::row_of(graph, genes, defect);
        let first_of_row = !rows_seen.contains(&row.name());
        rows_seen.push(row.name());
        let moves = crate::defects::move_chances(graph, genes, defect, search);
        let mut tried = Vec::new();
        for &(mutation, is_main, chance) in &moves {
            // Several draws of the move's own random choices: target node, relation, container, variant order.
            let mut children: Vec<Genes> = Vec::new();
            let draws = 16;
            let mut hits: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for draw in 0..draws {
                let mut random = crate::random::Random::new(search.random_seed.wrapping_add(draw));
                let mut seen = std::collections::HashSet::new();
                for mut child in m::apply_mutation(graph, genes, parent, defect, mutation, &mut random, search) {
                    if search.clear_avoided_on_move {
                        m::drop_stale_avoided(genes, &mut child);
                    }
                    if seen.insert(child.operation.clone()) {
                        *hits.entry(child.operation.clone()).or_default() += 1;
                    }
                    if !children.iter().any(|other| other.operation == child.operation) {
                        children.push(child);
                    }
                }
            }
            let mut scored: Vec<(f64, Genes)> = children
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
            "main": row.moves.iter().find(|entry| entry.is_main(search) && entry.enabled(search)).map(|entry| format!("{:?}", entry.mutation)),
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

/// One move of `try` on genes: the best of its variants by score with the parent's routes.
pub fn apply_try_move(
    graph: &DiagramGraph,
    context: &EvaluationContext,
    settings: &Settings,
    genes: &Genes,
    parent: &EvaluationSummary,
    moves: &TryMove,
) -> Result<Genes, String> {
    Ok(match moves {
        TryMove::Op(op, targets, variant) => {
            let variants = op_variants(graph, genes, parent, op, targets, settings)?;
            best_variant(context, settings, genes, parent, variants, variant.as_deref())
                .map_err(|error| format!("{op}: {error}"))?
        }
        TryMove::Defects(only) => {
            // The parent's defects come from its own evaluation with its routes.
            let mut own = genes.child();
            own.operation = "parent".to_string();
            let summary = evaluate(context, &own, Some(parent)).summary();
            defect_choice(graph, context, settings, genes, &summary, only.as_deref())?
        }
        TryMove::Put(cells, fresh) => {
            let mut child = genes.child();
            let mut moved = Vec::new();
            for (id, row, column) in cells {
                let node = graph
                    .nodes
                    .iter()
                    .position(|node| &node.id == id)
                    .ok_or_else(|| format!("no node {id}"))?;
                child.row[node] = *row;
                child.column[node] = *column;
                moved.push(node);
            }
            // A tall node takes the cells it covers along.
            graph.restore_covered(&mut child);
            child.normalize();
            child.changed_edges = if *fresh { (0..graph.edges.len()).collect() } else { graph.edges_touching(&moved) };
            child.operation = format!("put {}", cells.iter().map(|(id, row, column)| format!("{id}→{row},{column}")).collect::<Vec<_>>().join(" "));
            // The kind of an `auto` flow is a gene: when the given cells break the order under the kind the layout
            // has, the flow takes the first kind the cells fit.
            for flow in 0..graph.flows.len() {
                if crate::placement::placement_is_valid(graph, &child) {
                    break;
                }
                if graph.flows[flow].kind != crate::flows::FlowKind::Auto || child.flow_kinds.len() != graph.flows.len() {
                    continue;
                }
                let kept = child.flow_kinds[flow];
                let fits = crate::flows::CONCRETE_KINDS.iter().copied().find(|&kind| {
                    child.flow_kinds[flow] = kind;
                    crate::placement::placement_is_valid(graph, &child)
                });
                child.flow_kinds[flow] = fits.unwrap_or(kept);
            }
            if !crate::placement::placement_is_valid(graph, &child) {
                return Err("the cells are not a valid placement".to_string());
            }
            child
        }
    })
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
            let mut genes = crate::placement::initial_placement(&graph, 1, &settings.placement);
            genes.split_fans.clear();
            LayoutFile {
                format_version: LAYOUT_FORMAT_VERSION,
                engine_version: env!("CARGO_PKG_VERSION").to_string(),
                spec_hash: loaded.layout_hash.clone(),
                source_version: None,
                random_seed: 1,
                score: ScoreRecord { total: 0.0, parts: Default::default() },
                stats: None,
                genes,
                routing: None,
                ids: None,
            }
        }
    };
    layout.adopt_recorded_split(&graph);
    graph.restore_covered(&mut layout.genes);
    for id in split {
        let fan = graph.fans.iter().position(|fan| &fan.id == id).ok_or_else(|| format!("no fan {id}"))?;
        if !layout.genes.split_fans.contains(&fan) {
            layout.genes.split_fans.push(fan);
            layout.routing = None;
        }
    }
    let context = EvaluationContext::new(&graph, &sizes, settings);
    // The parent with its own routes: they are what the child inherits. A layout without routes is evaluated first,
    // and its genes take the relations that routing split at their source.
    let parent = match layout.routing.as_ref() {
        Some(record) => EvaluationSummary::from_routing_record(&graph, record),
        None => {
            let summary = evaluate(&context, &layout.genes, None).summary();
            layout.genes.split_at_source.clone_from(&summary.split_at_source);
            summary
        }
    };
    let parent_score = {
        let mut own = layout.genes.child();
        own.operation = "parent".to_string();
        evaluate(&context, &own, Some(&parent)).score.total
    };
    eprintln!("  parent score {parent_score:.1}");
    let mut child = apply_try_move(&graph, &context, settings, &layout.genes, &parent, moves)?;
    let operation = child.operation.clone();
    let evaluation = evaluate(&context, &child, Some(&parent));
    child.split_at_source.clone_from(&evaluation.split_at_source);
    let record = LayoutFile {
        format_version: LAYOUT_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: loaded.layout_hash.clone(),
        source_version: None,
        random_seed: settings.search.random_seed,
        score: score_record(&evaluation.score),
        stats: None,
        genes: graph.stored_genes(&child),
        routing: Some(evaluation.summary().routing_record(&graph)),
        ids: Some(previous::layout_ids(&graph, &child)),
    };
    let record = layout_line(&record)?;
    let summary = evaluation.summary();
    drop(evaluation);
    // The picture is drawn from the child's own routes: nothing is routed anew.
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
        None,
        Some(&summary),
        record,
    )?;
    Ok((geometry, score, operation))
}

/// The redraw command: the picture of a found layout, no search. The picture carries the layout it was drawn from: the
/// text a picture gave, word for word, so that a redraw with nothing changed repeats the picture byte for byte; a
/// layout JSON as one line, with the relations its routing record split at their source.
pub fn run_redraw(
    spec_file: &Path,
    found: FoundLayout,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
    source_version: Option<&str>,
) -> Result<(GeometryFile, crate::score::Score), String> {
    let (loaded, graph, sizes) = prepared(spec_file, settings)?;
    icons.check_pictures(&loaded.spec)?;
    let FoundLayout { mut layout, carried, file } = found;
    let layout_file = file.as_path();
    layout.adopt_recorded_split(&graph);
    let layout_text = match carried {
        Some(text) => text,
        None => layout_line(&layout)?,
    };
    if layout.genes.row.len() != graph.real_nodes {
        return Err(format!(
            "{}: layout belongs to another spec — {} nodes, while the spec has {}",
            layout_file.display(),
            layout.genes.row.len(),
            graph.real_nodes
        ));
    }
    graph.restore_covered(&mut layout.genes);
    if layout.spec_hash != loaded.layout_hash {
        // The layout keeps the cells of the nodes, not the rows they cover: a table edited since may make its node
        // take other rows, onto a neighbour or out of its place in a flow or a frame.
        if graph.real_nodes < graph.nodes.len() && !crate::placement::placement_is_valid(&graph, &layout.genes) {
            return Err(format!(
                "{}: the layout does not fit the spec — a node with a table takes other rows than the layout has room \
                 for, or the structure changed; run genetic draw",
                layout_file.display()
            ));
        }
        eprintln!("  spec changed after layout: geometry is built from the previous genes");
    }
    // Saved hub paths are used while valid on the genes' grid; the rest are searched anew.
    let saved_routes = layout
        .routing
        .as_ref()
        .map(|record| EvaluationSummary::from_routing_record(&graph, record));
    draw(
        &loaded,
        &graph,
        &sizes,
        settings,
        &layout.genes,
        outputs,
        icons,
        source_version.or(layout.source_version.as_deref()),
        saved_routes.as_ref(),
        layout_text,
    )
}
