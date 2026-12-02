//! End-to-end diagram path: spec → layout → compaction → geometry → SVG, and its parts for the commands.
//! A sequence takes a short path of its own: spec → geometry → SVG.

use crate::drawing::compaction::compact_layout;
use crate::routing::evaluation::{EvaluationContext, EvaluationSummary, evaluate};
use crate::placement::evolution::{SearchOutcome, search_layout};
use crate::commands::files::{LAYOUT_FORMAT_VERSION, LayoutFile, ScoreRecord, layout_line, read_layout_carried};
use crate::picture::GeometryFile;
use crate::genes::{Genes, Laying};
use crate::graph::DiagramGraph;
use crate::project::IconFolder;
use crate::placement::previous;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::spec::{LoadedSpec, load_spec};
use crate::drawing::svg::render_svg_with_block;
use std::path::{Path, PathBuf};

/// Where and under which name to write the picture.
pub struct OutputNames {
    pub svg: PathBuf,
}

impl OutputNames {
    /// `<folder>/<name>.svg`. The default name is the spec name without `-spec` and `.json`.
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
        OutputNames { svg: folder.join(format!("{name}.svg")) }
    }
}

pub struct LayoutRequest<'a> {
    pub spec_file: &'a Path,
    pub settings: &'a Settings,
    pub outputs: OutputNames,
    pub icons: IconFolder,
    pub quiet: bool,
    /// Search report folder, or None.
    pub trace_folder: Option<&'a Path>,
    /// The previous layout given explicitly, a picture or a layout JSON; without it — the layout the target picture
    /// carries. Carried onto the spec, it becomes one of the search lineages.
    pub layout_file: Option<&'a Path>,
    /// No previous layout: a new arrangement.
    pub relayout: bool,
}

/// A layout found for a drawing: the layout, the text a picture carried word for word, and the file it came from.
pub struct FoundLayout {
    pub layout: LayoutFile,
    pub carried: Option<String>,
    pub file: PathBuf,
}

/// The layout of a drawing: the one given; else the one the target picture carries — in its metadata, or in the root
/// cell of its draw.io diagram, a file draw.io saved among them. None — there is none: a file draw.io saved without a
/// layout is searched anew, as with `--relayout`.
pub fn found_layout(given: Option<&Path>, outputs: &OutputNames) -> Result<Option<FoundLayout>, String> {
    if let Some(file) = given {
        let (layout, carried) = read_layout_carried(file)?;
        return Ok(Some(FoundLayout { layout, carried, file: file.to_path_buf() }));
    }
    if !outputs.svg.exists() {
        return Ok(None);
    }
    let file = &outputs.svg;
    let svg = std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let Some(carried) = crate::commands::files::layout_in(&svg) else { return Ok(None) };
    let layout = serde_json::from_str(&carried).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(Some(FoundLayout { layout, carried: Some(carried), file: file.clone() }))
}

/// The spec of a file with the project's part laid over it — its tags, its default style and the icons of brands — and
/// the advice about that part.
pub(crate) fn project_spec(spec_file: &Path, settings: &Settings) -> Result<(LoadedSpec, Vec<String>), String> {
    let mut loaded = load_spec(spec_file, &settings.book, settings.project.tags())?;
    loaded.spec.attach_shapes(&settings.render.node_types);
    let mut advice = loaded.cascade.advice.clone();
    advice.extend(settings.project.apply(&mut loaded).map_err(|error| format!("{}: {error}", spec_file.display()))?);
    Ok((loaded, advice))
}

pub(crate) fn prepared(
    spec_file: &Path,
    settings: &Settings,
) -> Result<(LoadedSpec, DiagramGraph, RailSizes), String> {
    let (loaded, _) = project_spec(spec_file, settings)?;
    loaded.spec.refuse_direct(spec_file)?;
    // The texts decide how many slots a node takes; the graph gives the search a slot for each of them.
    let sizes = RailSizes::new(&loaded.spec, &settings.sizes, &settings.tags, &settings.grid);
    refuse_too_long(&sizes)?;
    for warning in crate::spec::field_warnings(&loaded.spec) {
        crate::notes::say(format!("warning: {warning}"));
    }
    let graph = graph_of(&loaded, &sizes, settings)?;
    warn_too_long(&sizes);
    Ok((loaded, graph, sizes))
}

/// The graph the search works on: the nodes with the slots their texts take, and what the settings and the looks
/// of the relations make of the fans, the ports and the rails.
fn graph_of(loaded: &LoadedSpec, sizes: &RailSizes, settings: &Settings) -> Result<DiagramGraph, String> {
    let mut graph = DiagramGraph::with_spans(&loaded.spec, &sizes.node_span)?;
    graph.allow_tall_fan_blocks();
    graph.join_strict_fans();
    let types = &settings.render.node_types;
    graph.line_keys = crate::looks::line_keys(&loaded.spec, types);
    graph.separate_incompatible(&graph.line_keys.clone());
    graph.head_rails = crate::looks::head_rails(&loaded.spec, types, settings.sizes.rail_pixels, settings.compaction.arrow_rails);
    graph.head_extents = crate::looks::head_extents(&loaded.spec, types, settings.sizes.rail_pixels);
    // A sequence draws no band: its relations are lines.
    if !loaded.spec.is_sequence() {
        graph.band_rails = crate::looks::band_rails(&loaded.spec, types, settings.sizes.rail_pixels);
        graph.link_band_chains();
    }
    graph.lane_reach = crate::drawing::geometry::multiport_reach(&loaded.spec, &graph, &settings.render, settings.sizes.rail_pixels);
    graph.lane_bodies = crate::drawing::geometry::lane_bodies(&loaded.spec, &graph, &settings.render, settings.sizes.rail_pixels);
    graph.lane_heads = (0..loaded.spec.relations.len()).map(|index| crate::looks::relation_head_reach(&loaded.spec, index, types)).collect();
    graph.end_piece_room =
        (0..loaded.spec.relations.len()).map(|index| crate::drawing::lines::end_piece_room(crate::looks::relation_look(&loaded.spec, index, types).as_ref())).collect();
    Ok(graph)
}

/// A child and a plate are never cut: one whose line does not stand whole in a node of the widest width stops the
/// command.
fn refuse_too_long(sizes: &RailSizes) -> Result<(), String> {
    if let Some((node, kind)) = sizes.too_long.paddings.first() {
        return Err(format!("node {node}: the padding of the shape of type \"{kind}\" leaves its texts no room in a node {} px wide — make it smaller", sizes.node_width_pixels));
    }
    if let Some((node, child)) = sizes.too_long.children.first() {
        return Err(format!("node {node}: child \"{child}\" does not fit a node {} px wide — shorten it", sizes.node_width_pixels));
    }
    match sizes.too_long.plates.first() {
        Some(tag) => Err(format!("tag {tag}: the plate does not fit a node {} px wide — shorten the label", sizes.node_width_pixels)),
        None => Ok(()),
    }
}

/// A picture whose spec has no `title` is named after its file: the name screen readers and embedding pages read.
fn name_untitled(geometry: &mut GeometryFile, svg: &Path) {
    if geometry.title.trim().is_empty() {
        if let Some(stem) = svg.file_stem() {
            geometry.title = stem.to_string_lossy().into_owned();
        }
    }
}

/// Warnings about the texts that do not fit a node of the widest width.
fn warn_too_long(sizes: &RailSizes) {
    for (what, nodes, advice) in [
        ("description is cut", &sizes.too_long.descriptions, "shorten the description or the name"),
        ("name is cut", &sizes.too_long.names, "shorten the name"),
        ("technology does not fit", &sizes.too_long.technologies, "shorten the technology"),
        ("cells of the table are cut", &sizes.too_long.tables, "shorten the cells of the widest column"),
    ] {
        if !nodes.is_empty() {
            crate::notes::say(format!(
                "warning: {what} in a node {} px wide: {} — {advice}",
                sizes.node_width_pixels,
                nodes.join(", ")
            ));
        }
    }
}

/// A spec of a kind drawn at once — a sequence or a Gantt chart: its geometry, then the picture. No search, no layout file — `draw`
/// and `redraw` are one command for it. None — the spec is of another kind and nothing is written.
pub fn run_direct(
    spec_file: &Path,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
) -> Result<Option<GeometryFile>, String> {
    let (loaded, _) = project_spec(spec_file, settings)?;
    if !loaded.spec.is_direct() {
        return Ok(None);
    }
    if loaded.spec.is_gantt() {
        icons.check_pictures(&loaded.spec)?;
        let (mut geometry, warnings) = crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, settings, crate::kinds::gantt::today_utc())?;
        for warning in warnings {
            crate::notes::say(format!("warning: {warning}"));
        }
        for hint in crate::kinds::gantt::stale_hints(&loaded.spec, crate::kinds::gantt::today_utc()) {
            crate::notes::say(format!("hint: {hint}"));
        }
        geometry.spec_text = Some(loaded.text.clone());
        name_untitled(&mut geometry, &outputs.svg);
        write_picture(outputs, &geometry, icons, settings)?;
        return Ok(Some(geometry));
    }
    icons.check_pictures(&loaded.spec)?;
    let sizes = crate::kinds::sequence::sequence_sizes(&loaded.spec, settings);
    refuse_too_long(&sizes)?;
    warn_too_long(&sizes);
    let fields = crate::spec::field_warnings(&loaded.spec).into_iter().chain(crate::kinds::sequence::field_warnings(&loaded.spec));
    for warning in fields.chain(crate::kinds::sequence::activation_warnings(&loaded.spec)) {
        crate::notes::say(format!("warning: {warning}"));
    }
    let mut geometry = crate::kinds::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, settings)?;
    for warning in crate::kinds::sequence::label_warnings(&geometry, &settings.sequence) {
        crate::notes::say(format!("warning: {warning}"));
    }
    geometry.spec_text = Some(loaded.text.clone());
    name_untitled(&mut geometry, &outputs.svg);
    write_picture(outputs, &geometry, icons, settings)?;
    Ok(Some(geometry))
}

/// Writes the picture of a geometry, with the draw.io diagram when the settings ask for it; then the note of what
/// the diagram leaves out of the picture, when it leaves out anything.
pub fn write_picture(outputs: &OutputNames, geometry: &GeometryFile, icons: &IconFolder, settings: &Settings) -> Result<(), String> {
    let block = settings.drawio.then(|| crate::drawing::drawio::block(geometry, icons, settings));
    let svg = render_svg_with_block(geometry, icons, &settings.render, &settings.sequence, block.as_deref());
    std::fs::write(&outputs.svg, svg).map_err(|error| format!("{}: {error}", outputs.svg.display()))?;
    if settings.drawio
        && let Some(note) = crate::drawing::drawio::left_out_note(&crate::drawing::drawio::left_out(geometry))
    {
        crate::notes::say(note);
    }
    Ok(())
}

/// Geometry from genes: evaluation, compaction, pixels.
pub(crate) fn geometry_of(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Laying,
    routes_of: Option<&EvaluationSummary>,
) -> Result<(GeometryFile, crate::score::Score), String> {
    geometry_with(loaded, graph, sizes, settings, genes, routes_of, |_| ()).map(|(geometry, score, ())| (geometry, score))
}

/// The same, and what `inspect` reads of the evaluation once the geometry is built.
pub(crate) fn geometry_with<T>(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Laying,
    routes_of: Option<&EvaluationSummary>,
    inspect: impl FnOnce(&mut crate::routing::evaluation::Evaluation) -> T,
) -> Result<(GeometryFile, crate::score::Score, T), String> {
    let context = EvaluationContext::new(graph, sizes, settings);
    let mut evaluation = evaluate(&context, genes, routes_of);
    for &edge in &evaluation.failed_edges {
        crate::notes::say(format!("relation {} is not routed: move nodes apart or simplify the diagram", graph.edges[edge].id));
    }
    for missing in &evaluation.labels.missing {
        crate::notes::say(format!("no room for label \"{}\": the label is not drawn", missing.text));
    }
    for relaxed in &evaluation.labels.relaxed {
        crate::notes::say(format!(
            "no clear room for label \"{}\": it stands beside lines of other relations (relaxed tier {})",
            relaxed.label.text, relaxed.tier
        ));
    }
    let compacted = compact_layout(graph, genes, &evaluation, sizes, &settings.compaction);
    let geometry = build_geometry(
        &loaded.spec,
        &loaded.spec_hash,
        graph,
        &compacted,
        sizes,
        &settings.render,
        &settings.tags,
        true,
    )?;
    let inspected = inspect(&mut evaluation);
    Ok((geometry, evaluation.score, inspected))
}

/// Geometry and SVG from genes: the geometry with the source version, then the markup that carries the spec and the
/// layout, one line of JSON.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Laying,
    outputs: &OutputNames,
    icons: &IconFolder,
    routes_of: Option<&EvaluationSummary>,
    layout_text: String,
) -> Result<(GeometryFile, crate::score::Score), String> {
    let (geometry, score) = geometry_of(loaded, graph, sizes, settings, genes, routes_of)?;
    Ok((written(loaded, settings, outputs, icons, geometry, layout_text)?, score))
}

/// The picture of a geometry written: the spec and the layout text it carries put in.
fn written(
    loaded: &LoadedSpec,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
    mut geometry: GeometryFile,
    layout_text: String,
) -> Result<GeometryFile, String> {
    geometry.spec_text = Some(loaded.text.clone());
    name_untitled(&mut geometry, &outputs.svg);
    geometry.layout_text = Some(layout_text);
    write_picture(outputs, &geometry, icons, settings)?;
    Ok(geometry)
}

/// A score as a layout keeps it: the total and the terms by name.
fn score_record(score: &crate::score::Score) -> ScoreRecord {
    ScoreRecord {
        total: score.total,
        parts: score.parts.iter().map(|(name, value)| (name.to_string(), serde_json::json!(value))).collect(),
    }
}

/// The text of a stored layout with the score of its drawing: a layout written by another engine, or by hand, holds a
/// score its picture no longer has. The rest stays word for word, and a text that holds the score already is kept as it
/// is, so that a redraw with nothing changed repeats the picture byte for byte.
fn with_drawn_score(text: String, score: &crate::score::Score) -> Result<String, String> {
    let mut layout: serde_json::Value = serde_json::from_str(&text).map_err(|error| format!("layout: {error}"))?;
    let drawn = serde_json::to_value(score_record(score)).map_err(|error| format!("layout: {error}"))?;
    if layout.get("score") == Some(&drawn) {
        return Ok(text);
    }
    layout["score"] = drawn;
    serde_json::to_string(&layout).map_err(|error| format!("layout: {error}"))
}

/// The layout a picture carries of genes evaluated on their routes: the score, the genes as stored, the routes and the
/// names; no structure hash and no stats of a search.
pub(crate) fn layout_record(
    graph: &DiagramGraph,
    spec_hash: &str,
    random_seed: u32,
    genes: &Laying,
    summary: &EvaluationSummary,
) -> LayoutFile {
    LayoutFile {
        format_version: LAYOUT_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: spec_hash.to_string(),
        structure_hash: None,
        random_seed,
        score: score_record(&summary.score),
        stats: None,
        // The placement alone: every picture lays it afresh (`lay::lay`), so the file keeps no routes and no
        // routing choice.
        genes: graph.stored_genes(&genes.placement()),
        ids: Some(previous::layout_ids(graph, &genes.placement())),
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
    match previous::adapt_layout(graph, &layout.genes, &ids) {
        Some(adapted) => {
            log(&format!(
                "previous layout carried over: {}",
                adapted.summary()
            ));
            Some(adapted.genes)
        }
        None => {
            log("could not carry the previous layout onto the spec");
            None
        }
    }
}

/// What `draw` did: drew from the layout of the picture already there, which still fits the spec, with its score; or
/// searched.
pub enum Drawn {
    Kept(crate::score::Score),
    Searched(Box<SearchOutcome<crate::routing::evaluation::EvaluationSummary>>),
}

/// The search of a drawing on the graph `prepared` built: its winner scored as it is drawn. `draw` and `bench` both
/// search by it, so a score of `bench` is the score of the picture `draw` draws with the same seed and limit.
pub(crate) fn search(
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    previous: Option<Genes>,
    log: &mut dyn FnMut(&str),
) -> SearchOutcome<EvaluationSummary> {
    let search_settings = settings.for_search();
    let context = EvaluationContext::new(graph, sizes, &search_settings);
    let mut outcome = if settings.quick.on {
        crate::placement::evolution::quick_layout(&context, log)
    } else {
        search_layout(&context, previous.map(Laying::from), log)
    };
    // The picture is a placement laid afresh by the one routing: the routes the search inherited were its estimate of
    // a placement. The winner's and the other candidates' are laid, and the cheapest laying wins.
    // 1. The finalist is chosen by its laying without the straight-band bonus (`routing.straight_band_bonus`): the
    //    bonus chooses among the routings of one placement, never between placements.
    let mut unbonused = settings.clone();
    unbonused.routing.straight_band_bonus = 0.0;
    //    The layings are independent of each other: they run on the search's threads, and the cheapest is taken in the
    //    order of the finalists, the winner first, as one after another would take it.
    let chosen = EvaluationContext::new(graph, sizes, &unbonused);
    let threads = crate::parallel::thread_count(settings.search.threads);
    let candidates = std::mem::take(&mut outcome.candidates);
    let finalists: Vec<&Laying> = std::iter::once(&outcome.best.genes).chain(&candidates).collect();
    let (mut genes, mut summary) = crate::parallel::map_in_parallel(&finalists, threads, |genes| crate::routing::lay::lay(&chosen, genes))
        .into_iter()
        .reduce(|best, laid| if laid.1.score.total < best.1.score.total - crate::score::ROUNDING { laid } else { best })
        .expect("the winner is laid");
    // 2. `search.final_frame_top` judges the lifts of the chosen placement's lower containers against it, and only them:
    //    the price of each container lower than a sibling beside it, on top of the laid score; the picture's score keeps
    //    none. The lifts are placements: laid without the straight-band bonus, as the finalists are.
    let price = settings.search.final_frame_top;
    if price > 0.0 {
        let judged = |genes: &Laying, total: f64| total + price * crate::placement::mutations::lower_frames(graph, genes).len() as f64;
        let mut best = judged(&genes, summary.score.total);
        // The lifts are all of the chosen placement: laid on the threads, judged in their order.
        let lifts = crate::placement::mutations::lift_children(graph, &genes, &settings.search);
        for laid in crate::parallel::map_in_parallel(&lifts, threads, |lift| crate::routing::lay::lay(&chosen, lift)) {
            if judged(&laid.0, laid.1.score.total) < best - crate::score::ROUNDING {
                best = judged(&laid.0, laid.1.score.total);
                (genes, summary) = laid;
            }
        }
    }
    if outcome.best.genes.row != genes.row || outcome.best.genes.column != genes.column {
        log(&format!("laid afresh, another finalist wins: {:.1}", summary.score.total));
    }
    // 3. The final placement laid once more with the straight-band bonus: its routing, not its slots, may change.
    let (genes, summary) = if settings.routing.straight_band_bonus > 0.0 {
        crate::routing::lay::lay(&EvaluationContext::new(graph, sizes, settings), &genes)
    } else {
        (genes, summary)
    };
    outcome.best.composition = genes.composition();
    outcome.best.genes = genes;
    outcome.best.score = summary.score.total;
    outcome.best.summary = std::sync::Arc::new(summary);
    outcome
}

/// The draw command: the layout of the picture already there while it fits the spec, else a layout search; then
/// SVG. Pixel geometry is built in memory: redraw draws the picture from the layout, there is no separate geometry
/// file.
pub fn run_layout(request: &LayoutRequest) -> Result<Drawn, String> {
    let (loaded, graph, sizes) = prepared(request.spec_file, request.settings)?;
    request.icons.check_pictures(&loaded.spec)?;
    let structure = graph.structure_hash();
    let quiet = request.quiet;
    let mut log = |message: &str| {
        if !quiet {
            eprintln!("  {message}");
        }
    };
    // Read before the search: the picture written after it takes the place of the target picture.
    let found = match request.layout_file {
        _ if request.relayout => None,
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
    // The picture already there, not one given: while its layout fits, it is drawn as it is.
    let fitting = found.as_ref().filter(|_| request.layout_file.is_none()).and_then(|found| fitting(found, &graph, &structure));
    if let Some((layout, _)) = fitting {
        let (_, score) = draw_from(&loaded, &graph, &sizes, request.settings, &layout, &request.outputs, &request.icons)?;
        return Ok(Drawn::Kept(score));
    }
    let previous = found.as_ref().and_then(|found| previous_genes(found, &graph, &mut log));
    let outcome = search(&graph, &sizes, request.settings, previous, &mut log);
    let seed = request.settings.search.random_seed;
    let layout = LayoutFile {
        structure_hash: Some(structure),
        stats: Some(outcome.stats.clone()),
        ..layout_record(&graph, &loaded.layout_hash, seed, &outcome.best.genes, &outcome.best.summary)
    };
    draw(
        &loaded,
        &graph,
        &sizes,
        request.settings,
        &outcome.best.genes,
        &request.outputs,
        &request.icons,
        Some(&outcome.best.summary),
        layout_line(&layout)?,
    )?;
    if let Some(folder) = request.trace_folder {
        crate::commands::dev::write_trace_report(
            folder,
            &loaded,
            &graph,
            &sizes,
            request.settings,
            &outcome,
            &request.icons,
        )?;
    }
    Ok(Drawn::Searched(Box::new(outcome)))
}

/// The layout fits the spec and is drawn without a search: it was searched on the structure of the spec and its slots
/// hold on the graph.
fn fitting(found: &FoundLayout, graph: &DiagramGraph, structure: &str) -> Option<(LayoutFile, String)> {
    if found.layout.structure_hash.as_deref() != Some(structure) {
        return None;
    }
    let (layout, text) = readied(found, graph).ok()?;
    crate::placement::seeding::placement_is_valid(graph, &layout.genes).then_some((layout, text))
}

/// A layout ready to draw from: the genes with the covered slots restored and the text the picture carries, or the
/// layout written anew; an error for a layout of another set of nodes.
fn readied(found: &FoundLayout, graph: &DiagramGraph) -> Result<(LayoutFile, String), String> {
    let mut layout = found.layout.clone();
    let text = match &found.carried {
        Some(text) => text.clone(),
        None => layout_line(&layout)?,
    };
    if layout.genes.row.len() != graph.real_nodes {
        return Err(format!(
            "{}: layout belongs to another spec — {} nodes, while the spec has {}",
            found.file.display(),
            layout.genes.row.len(),
            graph.real_nodes
        ));
    }
    graph.restore_covered(&mut layout.genes);
    Ok((layout, text))
}

/// The picture from a ready layout, its saved routes kept while they hold; the layout it carries holds the score of
/// this drawing.
#[allow(clippy::too_many_arguments)]
fn draw_from(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: &LayoutFile,
    outputs: &OutputNames,
    icons: &IconFolder,
) -> Result<(GeometryFile, crate::score::Score), String> {
    // Every picture is its placement laid afresh by the one routing: the routes and the routing choices a layout
    // carries are not read.
    let context = EvaluationContext::new(graph, sizes, settings);
    let (genes, routes) = crate::routing::lay::lay(&context, &Laying::from(layout.genes.clone()));
    let record = LayoutFile {
        structure_hash: layout.structure_hash.clone(),
        stats: layout.stats.clone(),
        ..layout_record(graph, &layout.spec_hash, layout.random_seed, &genes, &routes)
    };
    let (geometry, score) = geometry_of(loaded, graph, sizes, settings, &genes, Some(&routes))?;
    let layout_text = with_drawn_score(layout_line(&record)?, &score)?;
    Ok((written(loaded, settings, outputs, icons, geometry, layout_text)?, score))
}

/// The routes of a picture's placement laid afresh on a spec (`lay::lay`), as a routing record: for the tools that
/// read the routes of a picture, whose layout keeps the placement alone. The layout must fit the spec as a redraw's does.
pub fn laid_routes(spec_file: &Path, picture: &Path, settings: &Settings) -> Result<crate::picture::RoutingRecord, String> {
    let (_, graph, sizes) = prepared(spec_file, settings)?;
    let found = found_layout(Some(picture), &OutputNames::new(spec_file, None, None))?.ok_or_else(|| format!("{}: no layout", picture.display()))?;
    let (layout, _) = readied(&found, &graph)?;
    if !crate::placement::seeding::placement_is_valid(&graph, &layout.genes) {
        return Err(format!("{}: the slots are not a valid placement of {}", picture.display(), spec_file.display()));
    }
    let context = EvaluationContext::new(&graph, &sizes, settings);
    let (_, routes) = crate::routing::lay::lay(&context, &Laying::from(layout.genes.clone()));
    Ok(routes.routing_record(&graph))
}

/// The redraw command: the picture of a found layout, no search. The picture carries the layout of this drawing: the
/// placement of the layout it was given, laid afresh and written anew, so that a redraw with nothing changed repeats
/// the picture byte for byte. It holds the score of this drawing. Slots that are not a valid placement are refused, as `try --put` refuses them: nothing is drawn.
pub fn run_redraw(
    spec_file: &Path,
    found: FoundLayout,
    settings: &Settings,
    outputs: &OutputNames,
    icons: &IconFolder,
) -> Result<(GeometryFile, crate::score::Score), String> {
    let (loaded, graph, sizes) = prepared(spec_file, settings)?;
    icons.check_pictures(&loaded.spec)?;
    let (layout, _) = readied(&found, &graph)?;
    let changed = layout.spec_hash != loaded.layout_hash;
    if !crate::placement::seeding::placement_is_valid(&graph, &layout.genes) {
        // The layout keeps the slots of the nodes, not the rows they cover: a table edited since may make its node
        // take other rows, onto a neighbour or out of its place in a flow or a frame.
        return Err(match changed {
            true => format!(
                "{}: the layout does not fit the spec — a node with a table takes other rows than the layout has room \
                 for, or the structure changed; run genetic draw",
                found.file.display()
            ),
            false => format!("{}: the slots are not a valid placement", found.file.display()),
        });
    }
    if changed {
        crate::notes::say("spec changed after layout: geometry is built from the previous genes".to_string());
    }
    draw_from(&loaded, &graph, &sizes, settings, &layout, outputs, icons)
}

/// The pixel geometry of an architecture diagram from its compacted layout: the drawing's pieces (`geometry::pieces`),
/// then the passes over its lines and labels in their order — the finishing pass over the lines (`finish.rs`), the
/// lanes of a multiport and the labels beside them (`multiport`), the labels of a bundle shown once, a band's label
/// settled, every label on a clean place (`pixel_labels`) —, then the legend and the canvas. `finish` — the finishing
/// pass; `genetic check` draws without it to compare the picture before the pass with the one after.
#[allow(clippy::too_many_arguments)]
pub fn build_geometry(
    spec: &crate::spec::DiagramSpec,
    spec_hash: &str,
    graph: &DiagramGraph,
    layout: &crate::drawing::compaction::CompactedLayout,
    sizes: &RailSizes,
    settings: &crate::settings::RenderSettings,
    tags: &crate::settings::TagSettings,
    finish: bool,
) -> Result<GeometryFile, String> {
    use crate::drawing::geometry::{finish_geometry, finish_scene, lane_bodies, lane_lines, multiport_reach};
    use crate::routing::pixel_labels::{drop_bundled_labels, label_bundles, settle_band_labels, settle_clean_labels};
    let crate::drawing::geometry::Pieces { nodes, frames, grid, mut edges, mut notes } = crate::drawing::geometry::pieces(spec, graph, layout, sizes, settings)?;
    // The lanes the routing laid (`routing.lane_room`) come first: the finishing pass then sees the lines where they
    // are drawn, and leaves those in lanes where they stand. Else the lanes of a multiport stand about a band level
    // with the next band of its chain, after the pass.
    let laid = lane_lines(layout).iter().any(|&lane| lane);
    let scene = finish.then(|| finish_scene(layout, &nodes, &frames, sizes, multiport_reach(spec, graph, settings, sizes.rail_pixels)));
    let finish_sizes = crate::drawing::finish::FinishSizes::of(sizes, settings);
    let mut frozen: Vec<[bool; 2]> = Vec::new();
    let mut held = Vec::new();
    if let Some(scene) = scene.as_ref().filter(|_| !laid) {
        crate::drawing::finish::finish_pass(graph, scene, &mut edges, &finish_sizes, &[]);
        if !graph.band_chains.is_empty() {
            held = crate::drawing::finish::chain_held(graph, scene, &edges);
        }
    }
    // Lines of other looks at one port stand side by side; a band beside them always does.
    if finish || !graph.band_rails.is_empty() {
        let reach = multiport_reach(spec, graph, settings, sizes.rail_pixels);
        let faces: Vec<crate::routing::multiport::Face> = nodes
            .iter()
            .map(|node| crate::routing::multiport::Face {
                x0: node.x,
                y0: node.y,
                x1: node.x + node.width,
                y1: node.y + node.height,
                corner: crate::looks::corner_extent(crate::looks::NODE_CORNER_RADIUS, node.width, node.height),
            })
            .collect();
        let bands: Vec<bool> = (0..edges.len()).map(|edge| graph.band(edge).is_some()).collect();
        // The room of every relation's heads along its line and the reach of its body.
        let heads: Vec<[f64; 2]> = (0..edges.len()).map(|edge| crate::looks::relation_head_reach(spec, edge, &settings.node_types)).collect();
        let bodies = lane_bodies(spec, graph, settings, sizes.rail_pixels);
        let room = crate::routing::multiport::SideRoom { faces: &faces, bands: &bands, heads: crate::routing::multiport::HeadRoom { heads: &heads, bodies: &bodies } };
        let keys = crate::looks::line_keys(spec, &settings.node_types);
        let gap = crate::routing::multiport::LaneGap { lines: settings.multiport_gap, band: settings.band_lane_gap, bands: &bands, keep_off: settings.lanes_keep_off, apart: sizes.label_clearance * sizes.rail_pixels };
        let ends_before: Vec<Option<[[f64; 2]; 2]>> = edges.iter().map(|edge| Some([*edge.points.first()?, *edge.points.last()?])).collect();
        crate::routing::multiport::spread_bands(&mut edges, &keys, gap, &reach, &room, &held, &layout.lanes);
        // The ends the finishing pass leaves where they stand: those in the lanes laid, and the far ends a lane carried.
        frozen = layout
            .lanes
            .iter()
            .zip(&edges)
            .zip(&ends_before)
            .map(|((lanes, edge), before)| {
                let moved = |end: usize| {
                    let now = if end == 0 { edge.points.first() } else { edge.points.last() };
                    before.zip(now.copied()).is_some_and(|(before, now)| before[end] != now)
                };
                [0, 1].map(|end| laid && (lanes[end].is_some() || moved(end)))
            })
            .collect();
        // The labels stand beside the lanes the routing laid: none moves after them.
        if !laid {
            crate::routing::multiport::settle_lane_labels(&mut edges, &nodes, &reach, &gap, sizes.label_clearance * sizes.rail_pixels);
        }
    }
    if let Some(scene) = scene.as_ref().filter(|_| laid) {
        crate::drawing::finish::finish_pass(graph, scene, &mut edges, &finish_sizes, &frozen);
    }
    // Relations that run on as one line and carry one label show it once.
    let bundles = label_bundles(graph, &crate::looks::line_keys(spec, &settings.node_types), &edges, settings.labels_end_inset * sizes.rail_pixels);
    drop_bundled_labels(&mut edges, &bundles);
    if !graph.band_rails.is_empty() {
        let volumes: Vec<[f64; 2]> = nodes.iter().map(|node| crate::drawing::svg::volume_reach(node.volume, settings)).collect();
        settle_band_labels(&mut edges, &nodes, &volumes, &frames, spec, settings, sizes.label_clearance * sizes.rail_pixels);
        // Nothing may be drawn on a band once the bands have their places: what is, is named.
        let shapes: Vec<Option<crate::looks::BandShape>> = (0..edges.len())
            .map(|edge| {
                crate::looks::relation_look(spec, edge, &settings.node_types)
                    .and_then(|look| look.band)
            })
            .collect();
        let groups: Vec<u32> = graph.edges.iter().map(|edge| edge.group).collect();
        let halves: Vec<f64> = multiport_reach(spec, graph, settings, sizes.rail_pixels).iter().map(|reach| reach[0]).collect();
        notes.extend(crate::routing::multiport::band_overlaps(&edges, &shapes, &groups, &halves));
    }

    if settings.band_labels_clean {
        let halves = lane_bodies(spec, graph, settings, sizes.rail_pixels);
        let shapes: Vec<Option<crate::looks::BandShape>> =
            (0..edges.len()).map(|edge| crate::looks::relation_look(spec, edge, &settings.node_types).and_then(|look| look.band)).collect();
        let heads = crate::drawing::geometry::drawn_heads(&edges, &shapes, &settings.node_types);
        settle_clean_labels(graph, &mut edges, &bundles, &nodes, &frames, grid.as_ref(), &halves, &shapes, &heads, sizes, settings);
    }
    let mut geometry = finish_geometry(spec, spec_hash, nodes, frames, edges, Vec::new(), settings, tags, notes, [0.0, 0.0])?;
    geometry.grid = grid;
    Ok(geometry)
}
