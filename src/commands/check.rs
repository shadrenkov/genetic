//! Self-check of the engine on given specs: invariants of the initial placement, the routes, the hubs, the frames,
//! the score, the moves and the finishing pass. With a search — the winner does not depend on the cut-off or on the thread count, and
//! its geometry is sound. On a Gantt chart — that nothing of it overlaps and every label is whole. On every kind but
//! a Gantt chart — that the content of every node stands whole inside it: its child frames and tag plates inside the
//! box, none over another, every text inside its frame or plate, the box within the slots the node spans; a sequence
//! is checked for that alone. A broken invariant is a bug of the engine, not of the spec.

use crate::routing::evaluation::{EvaluationContext, EvaluationSummary, evaluate};
use crate::placement::evolution::search_layout;
use crate::commands::files::LayoutFile;
use crate::genes::{Genes, Laying};
use crate::pixels::EPSILON;
use crate::graph::DiagramGraph;
use crate::routing::hubs::HubGraph;
use crate::placement::seeding::{initial_placement, placement_is_valid};
use crate::random::Random;
use crate::settings::Settings;
use crate::sizes::{SlotRect, RailSizes};
use crate::spec::LoadedSpec;
use serde::Serialize;
use std::path::Path;

/// Seeds of the initial placements that are routed and scored.
const ROUTED_SEEDS: std::ops::RangeInclusive<u32> = 1..=3;
/// Two borders of the grid coincide when they differ by no more than the rounding of the geometry, pixels.
const BORDER_TOLERANCE_PIXELS: f64 = 0.011;
/// Seeds of the initial placements whose defects and moves are checked.
const MOVE_SEEDS: std::ops::RangeInclusive<u32> = 1..=2;

#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub spec: String,
    /// Initial placements built and how many of them are valid.
    pub placements: u32,
    pub valid_placements: u32,
    pub rigid_groups: usize,
    /// Broken invariants in words; empty when the spec passes.
    pub failures: Vec<String>,
    /// The last resort, no defect, by kind: the ends the port plan's rule would move but no free place takes, by
    /// reason, and the labels whose line has no clean place, by what they lie over.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub last_resort: LastResorts,
}

/// One kind of the last resort: how many, and the first of them in words.
#[derive(Debug, Default, Serialize)]
pub struct LastResort {
    pub count: usize,
    pub example: String,
}

/// The last resort by kind.
pub type LastResorts = std::collections::BTreeMap<String, LastResort>;

/// Counts `count` of the last resort of `kind`, `example` the first named.
pub(crate) fn add_last_resort(last_resort: &mut LastResorts, kind: &str, count: usize, example: impl FnOnce() -> String) {
    let entry = last_resort.entry(kind.to_string()).or_insert_with(|| LastResort { count: 0, example: example() });
    entry.count += count;
}

/// The words of the port plan's last resort, before its reason.
const PLAN_LAST_RESORT: &str = "the port plan";

pub struct CheckRequest<'a> {
    pub spec_file: &'a Path,
    pub settings: &'a Settings,
    /// Number of initial placements to build, seeds from 1.
    pub placements: u32,
    /// A saved layout whose defects must add up to its score like those of the initial placements.
    pub layout: Option<&'a Path>,
    /// Also run the short searches.
    pub search: bool,
}

pub fn run_check(request: &CheckRequest) -> Result<CheckReport, String> {
    let settings = request.settings;
    // A Gantt chart has no placements, routes or searches: its geometry is built and held to the rules of a neat
    // chart.
    let (loaded, _) = crate::commands::pipeline::project_spec(request.spec_file, settings)?;
    if loaded.spec.is_gantt() {
        let (geometry, _) = crate::kinds::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, settings, crate::kinds::gantt::today_utc())?;
        return Ok(CheckReport {
            spec: request.spec_file.display().to_string(),
            placements: 0,
            valid_placements: 0,
            rigid_groups: 0,
            failures: crate::kinds::gantt::check(&loaded.spec, &geometry, &settings.gantt),
            last_resort: Default::default(),
        });
    }
    // A sequence has no placements, routes or searches either: the content of its boxes is checked.
    if loaded.spec.is_sequence() {
        let sizes = crate::kinds::sequence::sequence_sizes(&loaded.spec, settings);
        let geometry = crate::kinds::sequence::build_sequence(&loaded.spec, &loaded.spec_hash, &sizes, settings)?;
        return Ok(CheckReport {
            spec: request.spec_file.display().to_string(),
            placements: 0,
            valid_placements: 0,
            rigid_groups: 0,
            failures: [check_content(&geometry.nodes, &sizes.content, settings.sizes.content_bottom_pixels), check_lifelines(&geometry, settings)].concat(),
            last_resort: Default::default(),
        });
    }
    let (loaded, graph, sizes) = crate::commands::pipeline::prepared(request.spec_file, settings)?;
    let mut failures = node_content_failures(&loaded.spec, &sizes, settings);
    let valid_placements = check_placements(&graph, settings, request.placements, &mut failures);
    check_repair(&graph, settings, &mut failures);
    check_frames(&graph, &sizes, &mut failures);
    check_grid(&loaded.spec, &graph, &sizes, settings, request.placements, &mut failures);
    check_routes_and_hubs(&graph, &sizes, settings, &mut failures);
    let mut layout: Option<LayoutFile> = request.layout.map(crate::commands::files::read_layout).transpose()?;
    if let Some(layout) = &mut layout {
        graph.restore_covered(&mut layout.genes);
        if !placement_is_valid(&graph, &layout.genes) {
            failures.push("layout: the slots are not a valid placement".to_string());
        }
    }
    let laying = layout.as_ref().map(|layout| Laying::from(layout.genes.clone()));
    check_finish(&loaded, &graph, &sizes, settings, laying.as_ref(), &mut failures)?;
    let mut last_resort = LastResorts::new();
    check_picture(&loaded, &graph, &sizes, settings, layout.as_ref(), &mut failures, &mut last_resort)?;
    if let Some(layout) = &layout {
        check_laid(&loaded, &graph, &sizes, settings, layout, &mut failures)?;
    }
    check_defects(&graph, &sizes, settings, layout.as_ref(), &mut failures);
    check_moves(&graph, &sizes, settings, &mut failures);
    if request.search {
        check_search(&loaded, &graph, &sizes, settings, &mut failures, &mut last_resort)?;
    }
    Ok(CheckReport {
        spec: request.spec_file.display().to_string(),
        placements: request.placements,
        valid_placements,
        rigid_groups: graph.strict_groups,
        failures,
        last_resort,
    })
}

/// The finishing pass over the routed placements and the given layout, drawn without it: after the pass no line
/// runs through a node, a label or a title, or comes closer to a line, a box or a frame border than the pass keeps,
/// where it did not before; a second pass over the same picture gives the same lines.
fn check_finish(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: Option<&Laying>,
    failures: &mut Vec<String>,
) -> Result<(), String> {
    let context = EvaluationContext::new(graph, sizes, settings);
    let render = &settings.render;
    let placements = ROUTED_SEEDS.filter_map(|seed| valid_placement(graph, seed, settings).map(|genes| (format!("seed {seed}"), genes)));
    for (name, genes) in placements.chain(layout.map(|genes| ("layout".to_string(), genes.clone()))) {
        let evaluation = evaluate(&context, &genes, None);
        let compacted = crate::drawing::compaction::compact_layout(graph, &genes, &evaluation, sizes, &settings.compaction);
        // The notes of this geometry are not those of the drawn picture, which has the finishing pass: they are
        // dropped.
        let geometry = crate::notes::muted(|| crate::commands::pipeline::build_geometry(&loaded.spec, &loaded.spec_hash, graph, &compacted, sizes, render, &settings.tags, false))?;
        let reach = crate::drawing::geometry::multiport_reach(&loaded.spec, graph, render, sizes.rail_pixels);
        let scene = crate::drawing::geometry::finish_scene(&compacted, &geometry.nodes, &geometry.frames, sizes, reach);
        let finish_sizes = crate::drawing::finish::FinishSizes::of(sizes, &settings.render);
        let mut once = geometry.edges.clone();
        crate::drawing::finish::finish_pass(graph, &scene, &mut once, &finish_sizes, &crate::drawing::geometry::lane_ends(&compacted));
        let mut twice = geometry.edges.clone();
        crate::drawing::finish::finish_pass(graph, &scene, &mut twice, &finish_sizes, &crate::drawing::geometry::lane_ends(&compacted));
        let failed = crate::drawing::finish::failures(graph, &scene, &geometry.edges, &once, &finish_sizes);
        failures.extend(failed.into_iter().map(|failure| format!("{name}: {failure}")));
        if serde_json::to_string(&once).ok() != serde_json::to_string(&twice).ok() {
            failures.push(format!("{name}: the finishing pass gives another picture the second time"));
        }
    }
    Ok(())
}

// The defect classes of a picture drawn: what a reader must never find in it.

/// Two parallel pieces of other relations nearer than they may stand count as touching only along more than this,
/// pixels: a corner where two lines part is no touch.
const TOUCH_LENGTH: f64 = 2.0;

/// Distances shorter than this are rounding, pixels.
const PICTURE_TOLERANCE: f64 = 0.25;
/// Two shares of a rail this near are one: the same sum taken in another order.
const SAME_SHARE: f64 = 1e-9;
/// How far a drawn end may stand off the outline it is drawn on to, pixels.
const OUTLINE_TOLERANCE: f64 = 1.0;

/// A sequence: the lifeline of a shaped participant starts on its outline, within OUTLINE_TOLERANCE — where a ray up
/// from the middle of the box's bottom first meets it.
fn check_lifelines(geometry: &crate::picture::GeometryFile, settings: &Settings) -> Vec<String> {
    let mut found = Vec::new();
    for trunk in &geometry.trunks {
        let Some(node) = geometry.nodes.iter().find(|node| node.id == trunk.node) else { continue };
        let Some(body) = node.outline_body(settings.render.outline_flatness_pixels) else { continue };
        let off = crate::shapes::distance_to(&body, trunk.from);
        if off > OUTLINE_TOLERANCE {
            found.push(format!("participant {}: its lifeline starts at ({:.1}, {:.1}), {off:.2} px off its outline", node.id, trunk.from[0], trunk.from[1]));
        }
    }
    found
}

/// The pictures drawn of the routed placements, as `draw` draws them, and of the given layout with its saved routes, as
/// `redraw` draws it (`picture_failures`).
fn check_picture(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: Option<&LayoutFile>,
    failures: &mut Vec<String>,
    last_resort: &mut LastResorts,
) -> Result<(), String> {
    for seed in ROUTED_SEEDS {
        if let Some(genes) = valid_placement(graph, seed, settings) {
            judge_picture(loaded, graph, sizes, settings, &genes, None, &format!("seed {seed}"), failures, last_resort)?;
        }
    }
    // The layout's picture is its placement laid afresh, as `draw` and `redraw` draw it: no route a file may keep.
    if let Some(layout) = layout {
        let context = EvaluationContext::new(graph, sizes, settings);
        let (laid, routes) = crate::routing::lay::lay(&context, &Laying::from(layout.genes.clone()));
        judge_picture(loaded, graph, sizes, settings, &laid, Some(&routes), "layout", failures, last_resort)?;
    }
    Ok(())
}

/// The picture `name` of `genes`, drawn as `draw` draws it with its notes dropped, held to the rules of a picture: its
/// defects (`picture_failures`) and the port plan's classes on its routes (`port_plan::faults`) go to `failures`; its
/// last resort is counted — the plan's refused ends by reason, the labels by what they lie over. The relations the
/// routing could not lay, whose stand-in lines the picture classes leave out: the draw names them unrouted.
#[allow(clippy::too_many_arguments)]
fn judge_picture(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    genes: &Laying,
    routes_of: Option<&EvaluationSummary>,
    name: &str,
    failures: &mut Vec<String>,
    last_resort: &mut LastResorts,
) -> Result<crate::picture::GeometryFile, String> {
    let missing = crate::routing::evaluation::labels_missing(graph, sizes, settings, &genes.split_fans);
    let inspect = |evaluation: &mut crate::routing::evaluation::Evaluation| {
        let buses = bus_failures(graph, &evaluation.router);
        ((crate::routing::port_plan::faults(&mut evaluation.router, &missing), evaluation.failed_edges.clone()), buses)
    };
    let (geometry, _, (((faults, refused), unrouted), buses)) =
        crate::notes::muted(|| crate::commands::pipeline::geometry_with(loaded, graph, sizes, settings, genes, routes_of, inspect))?;
    let (found, labels) = picture_failures(&loaded.spec, graph, sizes, settings, &geometry, &unrouted);
    for (reason, (count, example)) in refused {
        add_last_resort(last_resort, &format!("{PLAN_LAST_RESORT}, {reason}"), count, || format!("{name}: {example}"));
    }
    for (kind, example) in labels {
        add_last_resort(last_resort, kind, 1, || format!("{name}: {example}"));
    }
    failures.extend(found.into_iter().chain(faults).chain(buses).map(|failure| format!("{name}: {failure}")));
    Ok(geometry)
}

/// The buses of the routes laid: a piece of the slot layout several relations share while they share no end — no
/// source node all of them leave, no target node all of them enter. Lines on one piece are a fan out of one node or
/// into one node; a bus leaves the reader unable to tell where each line goes (`Router::shares_an_end`). One failure
/// per pair of relations, at the first piece they share.
fn bus_failures(graph: &DiagramGraph, router: &crate::routing::router::Router) -> Vec<String> {
    let mut pieces: std::collections::BTreeMap<(usize, usize), Vec<usize>> = std::collections::BTreeMap::new();
    for route in router.routes.iter().flatten() {
        for pair in route.crossings.windows(2) {
            let edges = pieces.entry((pair[0].min(pair[1]), pair[0].max(pair[1]))).or_default();
            if !edges.contains(&route.edge) {
                edges.push(route.edge);
            }
        }
    }
    let mut named = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for ((from, _), edges) in pieces.into_iter().filter(|(_, edges)| edges.len() > 1) {
        let one = |end: fn(&crate::graph::GraphEdge) -> usize| edges.iter().all(|&edge| end(&graph.edges[edge]) == end(&graph.edges[edges[0]]));
        if one(|edge| edge.source) || one(|edge| edge.target) {
            continue;
        }
        for (index, &first) in edges.iter().enumerate() {
            for &second in &edges[index + 1..] {
                let (a, b) = (&graph.edges[first], &graph.edges[second]);
                if a.source != b.source && a.target != b.target && named.insert((first.min(second), first.max(second))) {
                    let width = router.slots.width;
                    failures.push(format!(
                        "relations {} and {} share a piece at rail ({}, {}) with no end in common: a bus, not a fan",
                        a.id,
                        b.id,
                        from % width,
                        from / width
                    ));
                }
            }
        }
    }
    failures
}

/// The defects of a picture drawn, in words.
///
/// - A label over a line, a band, the turn of its own line, a node, a frame border or title or another label, or one
///   another relation's line passes as near as its own — nearer than `labels.ambiguity_distance` —, while its own line
///   has a clean place for it: the one definition of `labels::LabelRoom`, the label as drawn sliding along every
///   straight piece of its line on both sides. A label of a band may stand inside the body of its band, as
///   `multiport::band_overlaps` allows, which names a label on a band.
/// - Two labels whose texts cover each other, wherever they stand: no last resort.
/// - Two lines of other looks that run along each other nearer than their bodies and `render.multiport_gap` allow —
///   they touch, or lie on one track —, or a line along a band inside its outline (`band_overlaps`). Lines of one look
///   on one line share it by design.
/// - A corner of a line of another radius than its line's: its pieces leave its curve no room (`lines::drawn_corners`).
///
/// The stand-in line of a relation the routing could not lay (`unrouted`) is no line of the routing: it stands in the
/// way of the labels, and the draw names it unrouted; its own label and its touches are not judged.
///
/// With the labels whose line has no clean place — the last resort, no defect —, each with the kind of what it lies
/// over and in words.
pub(crate) fn picture_failures(
    spec: &crate::spec::DiagramSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    geometry: &crate::picture::GeometryFile,
    unrouted: &[usize],
) -> (Vec<String>, Vec<(&'static str, String)>) {
    use crate::routing::labels::{LabelRoom, Obstacle, RoomLine, Shortfall, Standing};
    let render = &settings.render;
    let pixels = sizes.rail_pixels;
    let edges = &geometry.edges;
    let halves = crate::drawing::geometry::lane_bodies(spec, graph, render, pixels);
    let keys = crate::looks::line_keys(spec, &render.node_types);
    let shapes: Vec<Option<crate::looks::BandShape>> =
        (0..edges.len()).map(|edge| crate::looks::relation_look(spec, edge, &render.node_types).and_then(|look| look.band)).collect();
    let drawn = crate::drawing::geometry::drawn_heads(edges, &shapes, &render.node_types);
    let room = crate::routing::pixel_labels::picture_room(edges, &geometry.nodes, &geometry.frames, geometry.grid.as_ref(), &halves, &shapes, &drawn);
    let room_of_picture = room;
    let (lines, nodes, titles, heads, borders) = (&room_of_picture.lines, &room_of_picture.nodes, &room_of_picture.titles, &room_of_picture.heads, &room_of_picture.borders);
    let groups: Vec<u32> = graph.edges.iter().map(|edge| edge.group).collect();
    let reach: Vec<f64> = crate::drawing::geometry::multiport_reach(spec, graph, render, pixels).iter().map(|reach| reach[0]).collect();
    let overlaps = crate::routing::multiport::band_overlaps_of(edges, &shapes, &groups, &reach);
    let name = |edge: usize| edges[edge].id.clone();
    let bundles = crate::routing::pixel_labels::label_bundles(graph, &keys, edges, settings.labels.end_inset * pixels);
    // The picture a label stands in, as the picture's passes bound it: its content but the labels.
    let bounds = crate::routing::pixel_labels::label_bounds(&geometry.nodes, &geometry.frames, edges, settings.render.canvas_margin_pixels);
    let mut found = Vec::new();
    let mut last_resort = Vec::new();
    for (edge, line) in edges.iter().enumerate() {
        let Some(label) = line.label.as_ref().filter(|_| !unrouted.contains(&edge)) else { continue };
        let others: Vec<crate::pixels::Area> =
            edges.iter().enumerate().filter(|&(other, _)| other != edge).filter_map(|(_, other)| other.label.as_ref().map(|label| label.text_box.area())).collect();
        let room = LabelRoom {
            lines,
            nodes,
            titles,
            heads,
            borders,
            labels: &others,
            bounds: [0.0, 0.0, bounds[0], bounds[1]],
            clearance: sizes.label_clearance * pixels,
            ambiguity: settings.labels.ambiguity_distance * pixels,
            label_gap: settings.labels.label_gap * pixels,
            margin: render.label_overlap_margin_pixels,
            read_along: true,
            along: settings.labels.read_along_distance * pixels,
        };
        let own = crate::routing::pixel_labels::own_lines(graph, edges, edge, &bundles[edge], lines);
        let area = label.text_box.area();
        // Drawn, a band's label may lie in the body of its own band: `band_overlaps` judges that.
        let inside = |index: usize| own[index] && lines[index].band;
        let standing = room.standing(area, false, &|index| own[index], &inside);
        let on_band = overlaps.iter().find_map(|overlap| match *overlap {
            crate::routing::multiport::BandOverlap::Label { label, band } if label == edge => Some(band),
            _ => None,
        });
        // A label over a band falls as short as one a line runs through.
        let mine = |index: usize| lines[index].edge == edge;
        let mut judged = room.judge(area, false, &|index| own[index], &mine, &inside);
        judged.shortfall = judged.shortfall.max(if on_band.is_some() { Shortfall::Through } else { Shortfall::Clean });
        // Its own lines: a fan's shared label stands beside any line of its fan.
        let pieces: Vec<usize> = (0..lines.len()).filter(|&index| own[index]).collect();
        let clearance = sizes.label_clearance * pixels;
        let step = settings.labels.picture_slide * pixels;
        let params = [clearance, clearance, step];
        let wraps = crate::routing::pixel_labels::label_wraps(label, settings.labels.lone_word_letters);
        let text = label.text.replace('\n', " ");
        let best = crate::routing::pixel_labels::best_wrapped_place(&room, &pieces, &wraps, params, &|index| own[index], &mine, None);
        // A wrap that leaves a short word alone while a joined one has a clean place that falls no shorter than its
        // place and the best place found, as the picture's last pass takes it — before the centring: a label is
        // centred in the wrap the repair leaves it.
        if let Some((_, place, wrap)) = crate::routing::pixel_labels::joined_place(&room, &pieces, &wraps, settings.labels.lone_word_letters, params, &|index| own[index], &mine, None)
            .filter(|(there, place, _)| on_band.is_none() && crate::routing::pixel_labels::joined_holds(&room, there, *place, &judged, best.as_ref().map(|(other, _, _)| other), &|index| own[index], &mine, &inside))
        {
            found.push(format!(
                "relation {}: its label «{}» leaves a short word alone on a line, while its line has a clean place for «{}» at ({:.1}, {:.1})",
                line.id,
                label.text.replace('\n', " / "),
                wraps[wrap].0.join(" / "),
                place[0],
                place[1]
            ));
            continue;
        }
        // A label off the middle of the visible gap its line crosses beside it while that place is clean — or, in a gap
        // too short to hold it clean, midway between its bounds while no place on its own lines falls no shorter than
        // `Shortfall::Near`; at it, a label stands where the centring puts it (`pixel_labels::centred_place`).
        let unclean = || judged.shortfall != Shortfall::Clean && best.as_ref().is_none_or(|(better, _, _)| better.shortfall > Shortfall::Near);
        let ambiguity = settings.labels.ambiguity_distance * pixels;
        let centred = crate::routing::pixel_labels::centred_place(&room, &room_of_picture, &|index| own[index], &mine, &inside, area, ambiguity, &unclean);
        if let Some(centred) = centred {
            let off = (centred[0] - area[0]).abs().max((centred[1] - area[1]).abs());
            if off <= PICTURE_TOLERANCE && on_band.is_none() {
                continue;
            }
            if off > PICTURE_TOLERANCE {
                found.push(format!(
                    "relation {}: its label «{}» stands {off:.1} px off the middle of the gap its line crosses there, a clean place at ({:.1}, {:.1})",
                    line.id,
                    label.text.replace('\n', " "),
                    centred[0],
                    centred[1]
                ));
                continue;
            }
        }
        // A wrap that leaves no short word alone, at a place that reads clean, where no such wrap has a place clean by
        // the stricter rule: the place the lone-word repair takes (`pixel_labels::joined_place`).
        let lone = |lines: &[String]| crate::routing::pixel_labels::leaves_lone_word(lines, settings.labels.lone_word_letters);
        if on_band.is_none() && !lone(&wraps[0].0) && room.reads_clean(area, false, &|index| own[index], &mine, &inside) {
            let joined: Vec<(Vec<String>, [f64; 2])> = wraps.iter().filter(|(lines, _)| !lone(lines)).cloned().collect();
            if crate::routing::pixel_labels::best_wrapped_place(&room, &pieces, &joined, params, &|index| own[index], &mine, None).is_none_or(|(judged, _, _)| judged.shortfall != Shortfall::Clean) {
                continue;
            }
        }
        let (kind, fault) = match (standing, on_band) {
            (_, Some(band)) => ("a label over a band", format!("lies over band {}", name(band))),
            (Standing::Clean, None) if judged.beside == 0.0 && room.reads_clean(area, false, &|index| own[index], &mine, &inside) => continue,
            (Standing::Clean, None) if judged.beside == 0.0 => ("a label not read as its own", "stands clean, but not beside its own lines as their label".to_string()),
            (Standing::Clean, None) => ("a label off its fan's trunk", format!("stands off its fan's trunk along {:.1} px", judged.beside)),
            (Standing::Over(Obstacle::Line(other)), None) => ("a label over a line", format!("lies over the line of {}", name(other))),
            (Standing::Over(Obstacle::Node(node)), None) => ("a label over a node", format!("lies over node {}", geometry.nodes[node].id)),
            (Standing::Over(Obstacle::Title(_)), None) => ("a label over a frame", "lies over a frame's title or nearer it than the overlap margin".to_string()),
            (Standing::Over(Obstacle::Head(_)), None) => ("a label over a head", "lies over the head of a band".to_string()),
            (Standing::Over(Obstacle::Border), None) => ("a label over a frame", "lies on a frame border or nearer it than its share of the clearance".to_string()),
            (Standing::Over(Obstacle::Label(_)), None) => ("a label near another label", "lies over another label".to_string()),
            (Standing::Over(Obstacle::Edge), None) => ("a label off the picture", "leaves the picture".to_string()),
            (Standing::Ambiguous(other), None) if judged.shortfall == Shortfall::Near => {
                ("a label near another line, nearer its own", format!("stands within the ambiguity distance of the line of {}, nearer its own", name(other)))
            }
            (Standing::Ambiguous(other), None) => ("a label as near another line as its own", format!("stands as near the line of {} as its own", name(other))),
        };
        // A label that does not read as its own while its line has a place that does: the picture's pass takes it.
        // One that reads as its own is failed only by a better place that reads so too.
        let reads = |place: crate::pixels::Area| room.reads_clean(place, false, &|index| own[index], &mine, &inside);
        let reads_now = on_band.is_none() && reads(area);
        if on_band.is_none() && !reads_now {
            if let Some((place, wrap)) = crate::routing::pixel_labels::reading_wrapped_place(&room, &pieces, &wraps, params, &|index| own[index], &mine, None) {
                found.push(format!(
                    "relation {}: its label «{text}» does not read as its own line's — {fault} —, while its line has a place that does at ({:.1}, {:.1}){}",
                    line.id,
                    place[0],
                    place[1],
                    if wrap > 0 { format!(", wrapped «{}»", wraps[wrap].0.join(" / ")) } else { String::new() }
                ));
                continue;
            }
        }
        let better = best
            .filter(|(better, place, _)| better.better_than(&judged, step) && (!reads_now || reads(*place)))
            .map(|(better, place, wrap)| (better, place, (wrap > 0).then(|| wraps[wrap].0.join(" / "))));
        match better {
            Some((better, place, wrap)) => found.push(format!(
                "relation {}: its label «{text}» {fault}, while its line has a place {} at ({:.1}, {:.1}){}",
                line.id,
                match better.shortfall {
                    shortfall if shortfall == judged.shortfall => format!("with other lines beside it, or off its fan's trunk, along {:.1} px, not {:.1}", better.beside, judged.beside),
                    Shortfall::Clean => "clean".to_string(),
                    Shortfall::Near => "nearer its own line than any other".to_string(),
                    Shortfall::Ambiguous => "with no line through it and every clearance kept".to_string(),
                    Shortfall::Through => "off the frames, the nodes and the labels".to_string(),
                    Shortfall::Border => "off the nodes, the titles, the heads and the labels".to_string(),
                    Shortfall::Broken => unreachable!("a broken place is never found"),
                },
                place[0],
                place[1],
                wrap.map(|lines| format!(", wrapped «{lines}»")).unwrap_or_default()
            )),
            // A clean place partly off its fan's trunk with no better one on its line is no last resort.
            None if standing == Standing::Clean => {}
            None => last_resort.push((kind, format!("relation {}: its label «{text}» {fault}", line.id))),
        }
    }
    // Two labels whose texts cover each other: never a last resort.
    for (index, first) in edges.iter().enumerate() {
        let Some(label) = first.label.as_ref().filter(|_| !unrouted.contains(&index)) else { continue };
        for (other, second) in edges.iter().enumerate().skip(index + 1).filter(|(other, _)| !unrouted.contains(other)) {
            let Some(next) = &second.label else { continue };
            let (a, b) = (label.text_box.area(), next.text_box.area());
            if crate::pixels::meets(&a, &b, PICTURE_TOLERANCE) {
                found.push(format!(
                    "relations {} and {}: their labels cover each other at ({:.1}, {:.1})",
                    name(index),
                    name(other),
                    a[0].max(b[0]),
                    a[1].max(b[1])
                ));
            }
        }
    }
    // Two lines of other looks along each other nearer than their bodies and the gap allow; a line over a band.
    for (index, first) in lines.iter().enumerate() {
        for second in &lines[index + 1..] {
            if first.edge == second.edge || first.horizontal() != second.horizontal() || unrouted.contains(&first.edge) || unrouted.contains(&second.edge) {
                continue;
            }
            let across = |piece: &RoomLine| if piece.horizontal() { (piece.y0, piece.x0, piece.x1) } else { (piece.x0, piece.y0, piece.y1) };
            let ((line_a, low_a, high_a), (line_b, low_b, high_b)) = (across(first), across(second));
            let along = high_a.min(high_b) - low_a.max(low_b);
            let apart = (line_a - line_b).abs();
            let key = |edge: usize| keys.get(edge).unwrap_or(&None);
            let shared = apart < PICTURE_TOLERANCE && [true, false].into_iter().any(|outgoing| crate::looks::LineKey::compatible(key(first.edge), key(second.edge), outgoing));
            let least = first.half + second.half + render.multiport_gap;
            if along > TOUCH_LENGTH && !shared && apart < least - PICTURE_TOLERANCE {
                let at = if first.horizontal() { [low_a.max(low_b), line_a] } else { [line_a, low_a.max(low_b)] };
                found.push(format!(
                    "relations {} and {}: their lines run {apart:.2} px apart over {along:.1} px from ({:.1}, {:.1}), less than {least:.2}",
                    name(first.edge),
                    name(second.edge),
                    at[0],
                    at[1]
                ));
            }
        }
    }
    // Class 7: the ends of two relations at one side of a node touch (`finish::touching_ends`).
    let boxes: Vec<crate::pixels::Rect> = geometry.nodes.iter().map(|node| crate::pixels::Rect::of_box(node.x, node.y, node.width, node.height)).collect();
    let reach = crate::drawing::geometry::multiport_reach(spec, graph, render, pixels);
    for touch in crate::picture::touching_ends(edges, &boxes, &reach, &keys, render.multiport_gap) {
        let [first, second] = touch.edges;
        if unrouted.contains(&first) || unrouted.contains(&second) {
            continue;
        }
        found.push(format!(
            "relations {} and {}: their ends at node {} stand {:.2} px apart at ({:.1}, {:.1}), less than {:.2}",
            name(first),
            name(second),
            geometry.nodes[touch.node].id,
            touch.apart,
            touch.at[0],
            touch.at[1],
            touch.least
        ));
    }
    // Class 9: an end in the box of a shaped node stands on its outline, as `lines::drawn_on` draws it there.
    let outlines: Vec<(&crate::picture::NodeGeometry, Vec<Vec<[f64; 2]>>)> =
        geometry.nodes.iter().filter_map(|node| Some((node, node.outline_body(render.outline_flatness_pixels)?))).collect();
    let boxed: Vec<(crate::pixels::Area, Vec<Vec<[f64; 2]>>)> = outlines.iter().map(|(node, body)| (node.area(), body.clone())).collect();
    for (index, edge) in edges.iter().enumerate().filter(|(index, _)| !unrouted.contains(index) && !outlines.is_empty()) {
        let points = crate::drawing::lines::drawn_on(&edge.points, &boxed);
        for end in [points[0], points[points.len() - 1]] {
            for (node, body) in &outlines {
                let [left, top, right, bottom] = crate::pixels::grown(node.area(), PICTURE_TOLERANCE);
                let off = crate::shapes::distance_to(body, end);
                if left <= end[0] && end[0] <= right && top <= end[1] && end[1] <= bottom && off > OUTLINE_TOLERANCE {
                    found.push(format!("relation {}: its end at ({:.1}, {:.1}) stands {off:.2} px off the outline of node {}", name(index), end[0], end[1], node.id));
                }
            }
        }
    }
    // Class 10: no drawn line runs through the name of a figure beside it (`svg::figure_name`).
    for node in geometry.nodes.iter().filter(|node| node.is_figure()) {
        let Some(text) = crate::drawing::svg::figure_name_box(node) else { continue };
        for (index, edge) in edges.iter().enumerate().filter(|(index, _)| !unrouted.contains(index)) {
            let points = crate::drawing::lines::drawn_on(&edge.points, &boxed);
            if points.windows(2).any(|pair| crate::pixels::overlaps(crate::looks::line_rect(pair[0], pair[1]), text)) {
                found.push(format!("relation {}: its line runs through the name of figure {}", name(index), node.id));
            }
        }
    }
    // Class 8: every corner of a line of the one radius of its line (`lines::drawn_corners`).
    for (index, edge) in edges.iter().enumerate().filter(|(index, _)| !unrouted.contains(index)) {
        let look = crate::looks::relation_look(spec, index, &render.node_types);
        for corner in crate::drawing::lines::drawn_corners(edge, look.as_ref()) {
            if corner.reach < corner.full - PICTURE_TOLERANCE {
                found.push(format!(
                    "relation {}: its corner at ({:.1}, {:.1}) turns with {:.0}% of the line's radius: its pieces leave its curve {:.2} px of {:.2}",
                    edge.id,
                    corner.at[0],
                    corner.at[1],
                    100.0 * corner.reach / corner.full,
                    corner.reach,
                    corner.full
                ));
            }
        }
    }
    for overlap in &overlaps {
        if let crate::routing::multiport::BandOverlap::Line { line, band, along } = *overlap
            && !unrouted.contains(&line)
            && !unrouted.contains(&band)
        {
            found.push(format!("relation {}: its line runs over band {} for {along:.0} px", name(line), name(band)));
        }
    }
    (found, last_resort)
}

/// The content of every node of an architecture diagram at the common width: its box within the slots it spans, its
/// blocks one under another, and what `check_content` holds for the frames and plates drawn.
fn node_content_failures(spec: &crate::spec::DiagramSpec, sizes: &RailSizes, settings: &Settings) -> Vec<String> {
    let rail = sizes.rail_pixels;
    let mut failures = Vec::new();
    let mut nodes = Vec::with_capacity(spec.nodes.len());
    for (index, node) in spec.nodes.iter().enumerate() {
        let (content, span, box_height) = (&sizes.node_content[index], sizes.node_span[index], sizes.node_box_height[index]);
        // The rails of the slots the node spans, with the corridors between them.
        let spanned = span * sizes.node_height + (span - 1) * sizes.row_gap;
        if box_height > spanned {
            failures.push(format!("node {}: its box of {box_height} rails passes the {span} slots it spans", node.id));
        }
        let height = box_height as f64 * rail;
        if !content.plain() && content.height > height + EPSILON {
            failures.push(format!("node {}: its content of {} px passes its box of {height} px", node.id, content.height));
        }
        let ends = content.tops.iter().zip(&content.heights).map(|(top, height)| top + height);
        if content.tops.iter().skip(1).zip(ends).any(|(next, end)| *next + EPSILON < end) {
            failures.push(format!("node {}: two blocks of its content overlap", node.id));
        }
        // The node drawn as the geometry draws it, at the left top of the canvas.
        let slot = if content.plain() { height } else { sizes.base_slot_pixels };
        let place = [0.0, 0.0, sizes.node_width_pixels, height];
        nodes.push(crate::drawing::geometry::node_geometry(node, &spec.tags, place, [slot, sizes.base_slot_pixels], sizes.name_fit, content, &sizes.content));
    }
    failures.extend(check_content(&nodes, &sizes.content, settings.sizes.content_bottom_pixels));
    failures
}

/// The child frames and tag plates of these nodes stand whole inside their nodes: inside the side paddings of the
/// node, under its texts and over the room `bottom` at its foot; no frame or plate over another, over the node's
/// picture or over its table; every name, description and label inside its frame or plate, every tag picture inside
/// its plate. Each failure names the node and the child or the tag.
pub fn check_content(nodes: &[crate::picture::NodeGeometry], sizes: &crate::content::ContentSizes, bottom: f64) -> Vec<String> {
    let mut failures = Vec::new();
    let pad = crate::text::NODE_TABLE_PADDING;
    for node in nodes {
        // The texts of a shaped node stand in the room its padding leaves.
        if let Some(shaped) = node.shape.as_ref().filter(|_| !node.is_figure()) {
            let [_, top, _, height] = shaped.content;
            let places = crate::drawing::svg::text_places(node);
            if places.texts_y + EPSILON < top || places.texts_y + places.top_height > top + height + EPSILON {
                failures.push(format!("node {}: its texts leave the room the padding of its shape leaves", node.id));
            }
        }
        // The box of the content: between the side paddings — of the room a shape's padding leaves —, from the foot of
        // the texts to the bottom room.
        let [room_x, _, room_width, _] = node.content_box();
        let [left, right, foot] = [room_x + pad, room_x + room_width - pad, node.y + node.height - bottom];
        // Every cell of a table stands between them.
        if let Some(table) = &node.table {
            let outside = table.rows.iter().any(|row| {
                row.iter().zip(&table.columns).any(|(cell, x)| {
                    !cell.is_empty() && (*x + EPSILON < left || x + crate::text::text_width(&crate::text::cell_text(cell), table.size) > right + EPSILON)
                })
            });
            if outside {
                failures.push(format!("node {}: a cell of its table leaves the room of its content", node.id));
            }
        }
        let inside = |[x, y, width, height]: [f64; 4], top_height: f64| {
            x + EPSILON >= left && x + width <= right + EPSILON && y + EPSILON >= node.y + top_height && y + height <= foot + EPSILON
        };
        let mut boxes: Vec<(String, [f64; 4])> = Vec::new();
        if let Some(children) = &node.children {
            for child in &children.items {
                let frame = [children.x, child.y, children.width, child.height];
                let name = format!("node {}: child \"{}\"", node.id, child.name.text);
                if !inside(frame, children.top_height) {
                    failures.push(format!("{name} leaves its node"));
                }
                // The texts end before the brand icon, or before the inset at the right of the frame.
                let end = match child.icon {
                    Some(_) => children.icon_x - sizes.children.mark_gap,
                    None => children.x + children.width - sizes.children.inset,
                };
                let lines = std::iter::once(&child.name).chain(&child.description);
                if lines.into_iter().any(|line| child.text_x + crate::text::text_width(&line.text, line.size) > end + EPSILON) {
                    failures.push(format!("{name}: a text leaves its frame"));
                }
                boxes.push((name, frame));
            }
        }
        if let Some(tags) = &node.tags {
            for plate in &tags.plates {
                let rect = [plate.x, plate.y, plate.width, plate.height];
                let name = format!("node {}: tag {}", node.id, plate.tag);
                if !inside(rect, tags.top_height) {
                    failures.push(format!("{name} leaves its node"));
                }
                let end = plate.x + plate.width - sizes.tags.padding;
                if plate.label.as_ref().is_some_and(|label| plate.label_x + crate::text::text_width(&label.text, label.size) > end + EPSILON) {
                    failures.push(format!("{name}: the label leaves its plate"));
                }
                let picture = plate.picture.as_ref().map(|picture| [picture.x, picture.y, picture.size, picture.size]);
                if picture.is_some_and(|[x, y, side, _]| {
                    x + EPSILON < plate.x || y + EPSILON < plate.y || x + side > plate.x + plate.width + EPSILON || y + side > plate.y + plate.height + EPSILON
                }) {
                    failures.push(format!("{name}: the picture leaves its plate"));
                }
                if let Some(table) = &node.table {
                    // The foot of the last row of the table: one pixel under its baseline.
                    let table_foot = table.y + 1.0 + (table.rows.len() as f64 - 1.0) * table.step;
                    if plate.y + EPSILON < table_foot {
                        failures.push(format!("{name} stands over the table"));
                    }
                }
                boxes.push((name, rect));
            }
        }
        let picture = node.picture.as_ref().map(|picture| [picture.x, picture.y, picture.size, picture.size]);
        for (at, (name, rect)) in boxes.iter().enumerate() {
            if let Some((other, _)) = boxes[at + 1..].iter().find(|(_, other)| overlap(*rect, *other)) {
                failures.push(format!("{name} overlaps {}", other.trim_start_matches(&format!("node {}: ", node.id))));
            }
            if picture.is_some_and(|picture| overlap(*rect, picture)) {
                failures.push(format!("{name} overlaps the picture of its node"));
            }
        }
    }
    failures
}

/// Two boxes `[x, y, width, height]` share some area or touch: frames and plates keep a gap between them.
fn overlap([ax, ay, aw, ah]: [f64; 4], [bx, by, bw, bh]: [f64; 4]) -> bool {
    crate::pixels::meets(&crate::pixels::area(ax, ay, aw, ah), &crate::pixels::area(bx, by, bw, bh), -EPSILON)
}

/// A valid initial placement keeps the order of the flows, the order and the extent of the bands of every binding
/// and the slots of the rigid groups. Returns the number of valid placements.
fn check_placements(graph: &DiagramGraph, settings: &Settings, count: u32, failures: &mut Vec<String>) -> u32 {
    let mut valid = 0;
    for seed in 1..=count {
        let genes = initial_placement(graph, seed, &settings.placement);
        if !placement_is_valid(graph, &genes) {
            continue;
        }
        valid += 1;
        let bound = crate::flows::all_bound_rects(graph, &genes);
        let placed = vec![true; graph.nodes.len()];
        let rects: Vec<Option<SlotRect>> = bound.iter().copied().map(Some).collect();
        if !crate::flows::flows_valid_among(graph, &genes, &rects, &placed) {
            failures.push(format!("seed {seed}: a valid placement breaks the order of a flow"));
        }
        for binding in crate::flows::bindings(graph) {
            if let Some(band) = crate::flows::first_violation(binding, &rects) {
                let previous = band - 1;
                failures.push(format!("seed {seed}: a valid placement puts band {band} of a binding before band {previous}"));
            }
            if !crate::flows::extent_holds(binding, &bound) {
                failures.push(format!("seed {seed}: a valid placement breaks the extent of a binding"));
            }
        }
        if !crate::flows::rigid_groups_hold(graph, &genes) {
            failures.push(format!("seed {seed}: a valid placement breaks a rigid group"));
        }
    }
    valid
}

/// The initial placement of a seed, normalized; None when it is invalid: the search drops such a placement too.
fn valid_placement(graph: &DiagramGraph, seed: u32, settings: &Settings) -> Option<Laying> {
    let mut genes = Laying::from(initial_placement(graph, seed, &settings.placement));
    genes.normalize();
    placement_is_valid(graph, &genes).then_some(genes)
}

/// Repair puts a broken rigid group back as a whole.
fn check_repair(graph: &DiagramGraph, settings: &Settings, failures: &mut Vec<String>) {
    let Some(group) = graph.rigid_groups[..graph.strict_groups].iter().find(|group| group.nodes.len() > 1) else {
        return;
    };
    // The last item of the group leaves it; the slots it covers stay behind.
    let last = group.nodes.iter().rposition(|&node| node < graph.real_nodes).expect("a group has nodes of the spec");
    let mut genes = Laying::from(initial_placement(graph, 1, &settings.placement));
    genes.row[group.nodes[last]] += 20;
    if placement_is_valid(graph, &genes) {
        failures.push("a broken rigid group passes as a valid placement".to_string());
    }
    match crate::flows::repair(graph, &genes, placement_is_valid) {
        Some(repaired) if crate::flows::rigid_groups_hold(graph, &repaired) => {}
        Some(_) => failures.push("repair leaves a rigid group broken".to_string()),
        None => failures.push("repair gives up on a broken rigid group".to_string()),
    }
}

/// The frame title sits in the corner under the top padding; the bottoms of nested frames stand apart. A cell of a
/// table without a title of its own — a plain cell, an area with an empty label — has none.
fn check_frames(graph: &DiagramGraph, sizes: &RailSizes, failures: &mut Vec<String>) {
    let offsets = sizes.frame_offsets(graph, &[], None);
    for (container, offset) in graph.containers.iter().zip(&offsets) {
        if let Some(table) = &sizes.table
            && container.area.is_some_and(|area| table.area(area).is_none())
        {
            if offset.title_width != 0.0 || offset.title_height != 0.0 {
                failures.push(format!("frame {}: a cell of a table has a title", container.id));
            }
            continue;
        }
        // A cell of the grid keeps its title at the inset of the grid; a shaped frame, in the room its padding leaves.
        let shaped = sizes.frame_paddings.iter().find(|(id, _)| *id == container.id).map_or(0.0, |(_, padding)| padding[0]);
        let inset = if container.area.is_some() { sizes.cell_room.title_inset } else { crate::text::FRAME_TITLE_INSET + shaped };
        if (offset.title_dy - inset / sizes.rail_pixels).abs() > SAME_SHARE {
            failures.push(format!("frame {}: the title is not in the corner", container.id));
        }
        if offset.top * sizes.rail_pixels < inset + crate::text::FRAME_TITLE_HEIGHT {
            failures.push(format!("frame {}: the top padding does not fit the title", container.id));
        }
        if container.parent.is_some_and(|parent| offsets[parent].bottom <= offset.bottom) {
            failures.push(format!("frame {}: the bottom touches the bottom of its parent", container.id));
        }
    }
}

/// The grid holds in every valid initial placement; `check_moves` holds it in every child of the moves too. The
/// frames of the routed placements, compacted, share their borders to the pixel.
fn check_grid(spec: &crate::spec::DiagramSpec, graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, count: u32, failures: &mut Vec<String>) {
    if graph.grid_bindings.is_empty() {
        return;
    }
    for seed in 1..=count {
        let Some(genes) = valid_placement(graph, seed, settings) else { continue };
        failures.extend(grid_failures(graph, &genes).into_iter().map(|failure| format!("seed {seed}: {failure}")));
    }
    let context = EvaluationContext::new(graph, sizes, settings);
    for seed in ROUTED_SEEDS {
        let Some(genes) = valid_placement(graph, seed, settings) else { continue };
        let evaluation = evaluate(&context, &genes, None);
        let compacted = crate::drawing::compaction::compact_layout(graph, &genes, &evaluation, sizes, &settings.compaction);
        failures.extend(border_failures(graph, &compacted, sizes).into_iter().map(|failure| format!("seed {seed}: {failure}")));
        failures.extend(table_failures(spec, graph, &compacted, sizes).into_iter().map(|failure| format!("seed {seed}: {failure}")));
    }
}

/// The table of a grid drawn as a table, in pixels: the outer rectangle holds the strips and every cell; the title
/// cell of a row spans the left strip and its row, of a column the top strip and its column, and the title cells of
/// one strip follow each other with no gap from the corner of the cells to the far border; a separator lies on
/// every border between two neighbouring title cells of a strip, across the whole table; the picture, the title and
/// the description of a title cell stand whole inside it. Empty for a grid drawn as frames.
fn table_failures(spec: &crate::spec::DiagramSpec, graph: &DiagramGraph, layout: &crate::drawing::compaction::CompactedLayout, sizes: &RailSizes) -> Vec<String> {
    let mut failures = Vec::new();
    let Some(grid) = crate::drawing::geometry::grid_geometry(spec, graph, layout, sizes, &|container| container) else {
        return failures;
    };
    let author = spec.grid.as_ref().expect("a table has a grid");
    let pixels = |rails: f64| crate::pixels::round(rails * sizes.rail_pixels);
    let near = |a: f64, b: f64| (a - b).abs() <= BORDER_TOLERANCE_PIXELS;
    let (right, bottom) = (grid.x + grid.width, grid.y + grid.height);
    let holds = |[x0, y0, x1, y1]: [f64; 4]| {
        x0 >= grid.x - BORDER_TOLERANCE_PIXELS
            && y0 >= grid.y - BORDER_TOLERANCE_PIXELS
            && x1 <= right + BORDER_TOLERANCE_PIXELS
            && y1 <= bottom + BORDER_TOLERANCE_PIXELS
    };
    for (container, frame) in layout.frames.iter().enumerate().filter(|(container, _)| graph.containers[*container].area.is_some()) {
        if !holds([frame.x0, frame.y0, frame.x1, frame.y1].map(pixels)) {
            failures.push(format!("the cell {} lies outside the table", graph.containers[container].id));
        }
    }
    for (row, strip_low, strip_high, far) in [(true, grid.x, grid.cells[0], bottom), (false, grid.y, grid.cells[1], right)] {
        let what = if row { "row" } else { "column" };
        let titles: Vec<&crate::picture::BandTitleGeometry> = grid.titles.iter().filter(|title| title.row == row).collect();
        let mut end = if row { grid.cells[1] } else { grid.cells[0] };
        for title in &titles {
            let ([across_low, across_high], [along_low, along_high]) = match row {
                true => ([title.x, title.x + title.width], [title.y, title.y + title.height]),
                false => ([title.y, title.y + title.height], [title.x, title.x + title.width]),
            };
            if !near(across_low, strip_low) || !near(across_high, strip_high) {
                failures.push(format!("the title cell of {what} {} leaves its strip", title.id));
            }
            if !near(along_low, end) {
                failures.push(format!("the title cell of {what} {} does not start where the one before ends", title.id));
            }
            end = along_high;
            let place = if row { &author.rows } else { &author.columns }.iter().position(|band| band.id == title.id).expect("a band of the grid");
            for &cell in &title.cells {
                let frame = &layout.frames[cell];
                let span = if row { [frame.y0, frame.y1] } else { [frame.x0, frame.x1] }.map(pixels);
                // An area over several bands starts in the first of them and ends in the last.
                let area = graph.containers[cell].area.expect("a cell of the grid");
                let bands = if row { area.row } else { area.column }.expect("a band of the area");
                let side = |own: bool, at: f64, along: f64, beyond: bool| if own { near(at, along) } else { beyond };
                if !side(bands.first == place, span[0], along_low, span[0] < along_low) || !side(bands.last == place, span[1], along_high, span[1] > along_high) {
                    failures.push(format!("the title cell of {what} {} is not as long as its cell {}", title.id, graph.containers[cell].id));
                }
            }
        }
        if !titles.is_empty() && !near(end, far) {
            failures.push(format!("the {what}s do not reach the border of the table"));
        }
        // A separator on every border between two title cells of the strip, from the outer border of the strip.
        for pair in titles.windows(2) {
            let at = if row { pair[1].y } else { pair[1].x };
            let across = |[from, to]: [[f64; 2]; 2]| match row {
                true => near(from[1], at) && near(to[1], at) && near(from[0], grid.x),
                false => near(from[0], at) && near(to[0], at) && near(from[1], grid.y),
            };
            if !grid.separators.iter().any(|separator| across(separator.points)) {
                failures.push(format!("no separator between the {what}s {} and {}", pair[0].id, pair[1].id));
            }
        }
    }
    // What a title cell holds stands whole inside it: the picture, the title and the description, each line no
    // wider than its block.
    for title in &grid.titles {
        let inside = |[x, y, width, height]: [f64; 4]| {
            x >= title.x - BORDER_TOLERANCE_PIXELS
                && y >= title.y - BORDER_TOLERANCE_PIXELS
                && x + width <= title.x + title.width + BORDER_TOLERANCE_PIXELS
                && y + height <= title.y + title.height + BORDER_TOLERANCE_PIXELS
        };
        let what = if title.row { "row" } else { "column" };
        let block = |text: &crate::picture::TextBoxGeometry| [text.x, text.y, text.width, text.height];
        let blocks = std::iter::once(("title", block(&title.text)))
            .chain(title.description.as_ref().map(|description| ("description", block(description))))
            .chain(title.picture.as_ref().map(|picture| ("picture", [picture.x, picture.y, picture.size, picture.size])));
        for (part, rect) in blocks {
            if !inside(rect) {
                failures.push(format!("the {part} of {what} {} leaves its title cell", title.id));
            }
        }
        let lines = title.lines.iter().map(|line| (line, title.text.size, &title.text));
        let described = title.description.iter().flat_map(|description| title.description_lines.iter().map(move |line| (line, description.size, description)));
        for (line, size, block) in lines.chain(described) {
            if crate::text::text_width(line, size) > block.width + BORDER_TOLERANCE_PIXELS {
                failures.push(format!("a line of {what} {} is wider than its title cell: {line}", title.id));
            }
        }
    }
    // No separator runs inside a cell or an area.
    let inside = |low: f64, at: f64, high: f64| low + BORDER_TOLERANCE_PIXELS < at && at < high - BORDER_TOLERANCE_PIXELS;
    for (container, frame) in layout.frames.iter().enumerate().filter(|(container, _)| graph.containers[*container].area.is_some()) {
        let [x0, y0, x1, y1] = [frame.x0, frame.y0, frame.x1, frame.y1].map(pixels);
        for separator in &grid.separators {
            let [[fx, fy], [tx, ty]] = separator.points;
            let crosses = match fy == ty {
                true => inside(y0, fy, y1) && fx < x1 - BORDER_TOLERANCE_PIXELS && tx > x0 + BORDER_TOLERANCE_PIXELS,
                false => inside(x0, fx, x1) && fy < y1 - BORDER_TOLERANCE_PIXELS && ty > y0 + BORDER_TOLERANCE_PIXELS,
            };
            if crosses {
                failures.push(format!("a separator runs inside the cell {}", graph.containers[container].id));
            }
        }
    }
    // The title of an area stands inside its frame, and no node of the area stands on it.
    for title in &grid.areas {
        for &cell in &title.cells {
            let frame = &layout.frames[cell];
            let [x0, y0, x1, y1] = [frame.x0, frame.y0, frame.x1, frame.y1].map(pixels);
            if title.x < x0 || title.y < y0 || title.x + title.width > x1 || title.y + title.height > y1 {
                failures.push(format!("the title of area {} leaves its area", title.id));
            }
            for &node in graph.containers[cell].all_nodes.iter().filter(|&&node| node < graph.real_nodes) {
                let node_box = &layout.node_boxes[node];
                let [nx0, ny0, nx1, ny1] = [node_box.x0, node_box.y0, node_box.x1, node_box.y1].map(pixels);
                if nx0 < title.x + title.width && title.x < nx1 && ny0 < title.y + title.height && title.y < ny1 {
                    failures.push(format!("node {} stands on the title of area {}", graph.nodes[node].id, title.id));
                }
            }
        }
    }
    failures
}

/// The borders of the cells of the grid in pixels: the cells of a band share its two borders along the axis — the
/// cells of a column one left and one right, of a row one top and one bottom —, and a band ends where the next one
/// begins, or where the empty bands between them begin, which hold their room.
fn border_failures(graph: &DiagramGraph, layout: &crate::drawing::compaction::CompactedLayout, sizes: &RailSizes) -> Vec<String> {
    let pixels = |rails: f64| crate::pixels::round(rails * sizes.rail_pixels);
    let mut failures = Vec::new();
    // Every node stands inside the frame of its area.
    for (cell, container) in graph.containers.iter().enumerate().filter(|(_, container)| container.area.is_some()) {
        let frame = &layout.frames[cell];
        let [x0, y0, x1, y1] = [frame.x0, frame.y0, frame.x1, frame.y1].map(pixels);
        for &node in container.all_nodes.iter().filter(|&&node| node < graph.real_nodes) {
            let node_box = &layout.node_boxes[node];
            let [nx0, ny0, nx1, ny1] = [node_box.x0, node_box.y0, node_box.x1, node_box.y1].map(pixels);
            if nx0 < x0 || ny0 < y0 || nx1 > x1 || ny1 > y1 {
                failures.push(format!("node {} leaves the frame of its area {}", graph.nodes[node].id, container.id));
            }
        }
    }
    for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == crate::flows::Extent::Full) {
        let what = binding.axis.name();
        let span = |frame: &crate::slots::FrameRect| {
            let (low, high) = frame.span(binding.axis);
            (pixels(low), pixels(high))
        };
        let name = |band: &[usize]| band.iter().map(|&cell| graph.containers[cell].id.as_str()).collect::<Vec<_>>().join(", ");
        // The cells on one side of a line share their border there.
        let border = |cells: &[usize], end: bool, failures: &mut Vec<String>| -> Option<f64> {
            let mut borders = cells.iter().map(|&cell| {
                let (low, high) = span(&layout.frames[cell]);
                if end { high } else { low }
            });
            let first = borders.next()?;
            if borders.any(|other| other != first) {
                failures.push(format!("the cells {} of one {what} differ in their borders", name(cells)));
            }
            Some(first)
        };
        for (line, before, after) in binding.lines() {
            let (Some(end), Some(start)) = (border(&before, true, &mut failures), border(&after, false, &mut failures)) else { continue };
            let between: f64 = layout
                .bands
                .iter()
                .filter(|band| band.axis == binding.axis && graph.grid_empty_bands[band.empty].before == line)
                .map(|band| span(&band.frame).1 - span(&band.frame).0)
                .sum();
            if (end + between - start).abs() > BORDER_TOLERANCE_PIXELS {
                failures.push(format!("the {what} of {} does not end where the {what} of {} begins", name(&before), name(&after)));
            }
        }
    }
    failures
}

/// The invariant of the grid in slots: every node inside the rectangle of its cell, the rows and the columns in
/// spec order, the cells of a band on one span of slot lines along the axis, every band starting on the line after
/// the previous one ends. Empty without a grid.
fn grid_failures(graph: &DiagramGraph, genes: &Laying) -> Vec<String> {
    let mut failures = Vec::new();
    if graph.grid_bindings.is_empty() {
        return failures;
    }
    let rects = crate::flows::all_bound_rects(graph, genes);
    for (index, container) in graph.containers.iter().enumerate().filter(|(_, container)| container.area.is_some()) {
        let rect = &rects[index];
        let mut outside: Vec<&str> = container
            .all_nodes
            .iter()
            .filter(|&&node| {
                let (row, column) = (genes.row[node], genes.column[node]);
                row < rect.first_row || row > rect.last_row || column < rect.first_column || column > rect.last_column
            })
            .map(|&node| graph.nodes[node].id.as_str())
            .collect();
        outside.dedup();
        failures.extend(outside.into_iter().map(|node| format!("node {node} leaves its cell {}", container.id)));
    }
    let placed: Vec<Option<SlotRect>> = rects.iter().copied().map(Some).collect();
    for binding in &graph.grid_bindings {
        let what = binding.axis.name();
        let name = |cells: &[usize]| {
            let cells: Vec<&str> = cells.iter().map(|&container| graph.containers[container].id.as_str()).collect();
            cells.join(", ")
        };
        let violation = crate::flows::first_violation(binding, &placed);
        // The cells on one side of a line share their slot line there.
        let slot = |cells: &[usize], end: bool, failures: &mut Vec<String>| -> Option<i32> {
            let mut lines = cells.iter().map(|&container| {
                let (first, last) = rects[container].span(binding.axis);
                if end { last } else { first }
            });
            let first = lines.next()?;
            if lines.any(|other| other != first) {
                failures.push(format!("the cells {} differ in their {what} slots", name(cells)));
            }
            Some(first)
        };
        for (line, before, after) in binding.lines() {
            if violation == Some(line) {
                failures.push(format!("the {what} of {} stands before the {what} of {}", name(&after), name(&before)));
            }
            if let (Some(end), Some(start)) = (slot(&before, true, &mut failures), slot(&after, false, &mut failures))
                && end + 1 != start
            {
                failures.push(format!("the {what} of {} does not start on the slot line after the {what} of {}", name(&after), name(&before)));
            }
        }
    }
    failures
}

/// Routes of the initial placements are orthogonal and end on the sides of their nodes, the relations of strict
/// fans on the fans' sides; an unchanged child
/// repeats the score; the hubs of the first placement cover the slot layout except the nodes.
fn check_routes_and_hubs(graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, failures: &mut Vec<String>) {
    let context = EvaluationContext::new(graph, sizes, settings);
    let search_settings = settings.for_search();
    let search = EvaluationContext::new(graph, sizes, &search_settings);
    for seed in ROUTED_SEEDS {
        let Some(genes) = valid_placement(graph, seed, settings) else { continue };
        let evaluation = evaluate(&context, &genes, None);
        if !evaluation.score.total.is_finite() {
            failures.push(format!("seed {seed}: the score is not a number"));
        }
        let slots = &evaluation.router.slots;
        // Frames keep apart by the slot layout itself: the score does not price a contact. The bottom of a nested frame may
        // lie next to the bottom of its parent. The cells of the grid share their borders instead: `check_grid`.
        for (index, first) in slots.frame_rects.iter().enumerate() {
            for second in &slots.frame_rects[index + 1..] {
                let (a, b) = (first.container, second.container);
                if graph.bound_neighbours(a, b) {
                    continue;
                }
                let nested = graph.container_contains(a, b) || graph.container_contains(b, a);
                let mut touches = crate::score::frame_touches(first, second, settings.score.frame_min_gap);
                if nested && (first.y1 - second.y1).abs() < settings.score.frame_min_gap {
                    touches = touches.saturating_sub(1);
                }
                if touches > 0 {
                    failures.push(format!(
                        "seed {seed}: frames {} and {} run closer than the frame gap",
                        graph.containers[a].id, graph.containers[b].id
                    ));
                }
            }
        }
        // The relations of one group share a port only to leave it together or to enter it together.
        for uses in &evaluation.router.port_uses {
            let mixed = uses.iter().any(|first| {
                uses.iter().any(|second| first.group == second.group && first.outgoing && !second.outgoing)
            });
            if mixed {
                let edge = &graph.edges[uses[0].edge];
                failures.push(format!(
                    "seed {seed}: relations of one group enter and leave one port, relation {}",
                    edge.id
                ));
            }
        }
        for route in evaluation.router.routes.iter().flatten() {
            let edge = &graph.edges[route.edge];
            if route.points.windows(2).any(|pair| pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1) {
                failures.push(format!("seed {seed}: diagonal segment in relation {}", edge.id));
            }
            // A relation of a strict fan leaves and enters by the fan's sides.
            if let Some(avoided) = crate::flows::strict_avoided_sides(graph, &genes, route.edge)
                && (avoided.outgoing.contains(&route.source_side) || avoided.incoming.contains(&route.target_side))
            {
                failures.push(format!("seed {seed}: relation {} of a strict fan is off the fan's sides", edge.id));
            }
            for (point, node) in [(route.points[0], edge.source), (*route.points.last().unwrap(), edge.target)] {
                let node_box = slots.node_boxes[node];
                let (x, y) = (point.0 as f64, point.1 as f64);
                let on_vertical_side = (x == node_box.x0 || x == node_box.x1) && y >= node_box.y0 && y <= node_box.y1;
                let on_horizontal_side = (y == node_box.y0 || y == node_box.y1) && x >= node_box.x0 && x <= node_box.x1;
                if !on_vertical_side && !on_horizontal_side {
                    failures.push(format!("seed {seed}: end of relation {} is not on a node side", edge.id));
                }
            }
        }
        if seed == *ROUTED_SEEDS.start() {
            check_hubs(graph, sizes, slots, &genes, "", failures);
        }
        // An unchanged child scores as its parent, as the picture evaluates and as the search does (with the port plan
        // in its search form).
        if !unchanged_child_scores_alike(&context, &genes, evaluation) {
            failures.push(format!("seed {seed}: an unchanged child gets a different score"));
        }
        if !unchanged_child_scores_alike(&search, &genes, evaluate(&search, &genes, None)) {
            failures.push(format!("seed {seed}: an unchanged child gets a different score in the search"));
        }
        if let Some((laid, again)) = laid_and_laid_again(graph, &context, &genes) {
            failures.push(format!("seed {seed}: the placement laid afresh scores {laid}, laid again from what its layout keeps {again}"));
        }
    }
}

/// The one routing of a placement repeats: the placement laid afresh (`lay::lay`), written as a layout file keeps
/// it and read back, then laid again, scores the same with the same routes. The two totals when they differ.
fn laid_and_laid_again(graph: &DiagramGraph, drawn: &EvaluationContext, genes: &Laying) -> Option<(f64, f64)> {
    let (kept, summary) = crate::routing::lay::lay(drawn, genes);
    let mut stored: Genes = serde_json::from_str(&serde_json::to_string(&graph.stored_genes(&kept.placement())).ok()?).ok()?;
    graph.restore_covered(&mut stored);
    let (_, again) = crate::routing::lay::lay(drawn, &Laying::from(stored));
    let record = |summary: &crate::routing::evaluation::EvaluationSummary| serde_json::to_string(&summary.routing_record(graph)).ok();
    let same = again.score.total == summary.score.total && record(&again) == record(&summary);
    (!same).then_some((summary.score.total, again.score.total))
}

/// A picture's routes are its placement laid afresh: the placement of the given layout laid by the one routing and drawn
/// scores what the layout keeps; else the picture was drawn by another routing and is to be drawn again.
fn check_laid(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: &LayoutFile,
    failures: &mut Vec<String>,
) -> Result<(), String> {
    let context = EvaluationContext::new(graph, sizes, settings);
    let (genes, routes) = crate::routing::lay::lay(&context, &Laying::from(layout.genes.clone()));
    let (_, score) = crate::commands::pipeline::geometry_of(loaded, graph, sizes, settings, &genes, Some(&routes))?;
    if (score.total - layout.score.total).abs() > crate::score::ROUNDING {
        failures.push(format!(
            "layout: the picture keeps the score {:.1}, its placement laid afresh draws {:.1}: it was drawn by another routing; draw it again",
            layout.score.total, score.total
        ));
    }
    Ok(())
}

/// Whether the child with the genes of the kept layout — with the relations its routing split at their source, the
/// sides of its fan hubs and its rails — scores as `evaluation` of `genes` did. Unrouted relations are searched anew by
/// the child in a different setting, so the comparison holds only when all are routed.
fn unchanged_child_scores_alike(context: &EvaluationContext, genes: &Laying, evaluation: crate::routing::evaluation::Evaluation) -> bool {
    if !evaluation.failed_edges.is_empty() {
        return true;
    }
    let mut kept = genes.clone();
    kept.split_at_source.clone_from(&evaluation.split_at_source);
    kept.fan_hub_sides.clone_from(&evaluation.fan_hub_sides);
    kept.extra_column_rails.clone_from(&evaluation.extra_column_rails);
    kept.extra_row_rails.clone_from(&evaluation.extra_row_rails);
    let total = evaluation.score.total;
    evaluate(context, &kept, Some(&evaluation.summary())).score.total == total
}

/// The hubs cover the slot layout except the nodes: a node of `k` rows takes the hubs of those of its `k` rows and of
/// the `k − 1` corridors between them that its box reaches — at least down to its middle row, beside which its side
/// hubs stand —, each under its box; the bands of its span below a box drawn shorter than its rows stay open, so a
/// line passes there; and it has a hub on every side.
fn check_hubs(
    graph: &DiagramGraph,
    sizes: &RailSizes,
    slots: &crate::slots::SlotLayout,
    genes: &Laying,
    label: &str,
    failures: &mut Vec<String>,
) {
    let hubs = HubGraph::build(
        slots,
        sizes.node_width,
        sizes.node_height,
        sizes.min_run,
        (0..graph.real_nodes)
            .map(|node| (genes.column[node] as usize, genes.row[node] as usize, sizes.span_of(node) as usize)),
    );
    let (columns, rows) = (slots.column_starts.len(), slots.row_starts.len());
    if hubs.vertical.len() != 2 * columns + 1 || hubs.horizontal.len() != 2 * rows + 1 {
        failures.push(format!("{label}hub lanes do not match the slot layout"));
    }
    // The bands of a node's span, from its first row down: taken where its box reaches, or down to its middle row.
    let horizontal = &hubs.horizontal;
    let bands = |node: usize| -> Vec<(usize, bool)> {
        let span = sizes.span_of(node) as usize;
        let top = 2 * genes.row[node] as usize + 1;
        let middle = top + (span - 1) / 2 * 2;
        let reach = slots.node_boxes[node].y1;
        (top..top + 2 * span - 1).map(|j| (j, j <= middle || f64::from(horizontal[j].from) < reach)).collect()
    };
    let taken: usize = (0..graph.real_nodes).map(|node| bands(node).iter().filter(|&&(_, taken)| taken).count()).sum();
    let existing = hubs.exists.iter().filter(|&&exists| exists).count();
    if existing != hubs.hub_count() - taken {
        failures.push(format!("{label}hubs do not cover the slot layout except the nodes"));
    }
    for (node, data) in graph.nodes.iter().enumerate().take(graph.real_nodes) {
        let node_box = slots.node_boxes[node];
        let (i, _) = hubs.node_slots[node];
        for (j, taken) in bands(node) {
            let hub = i + j * hubs.width();
            let (x, y) = hubs.center(hub);
            let under = x as f64 > node_box.x0 && (x as f64) < node_box.x1 && y as f64 > node_box.y0;
            if taken && (hubs.exists[hub] || !under) {
                failures.push(format!("{label}node {}: its hub is open or off its centre", data.id));
            }
            if !taken && !hubs.exists[hub] {
                failures.push(format!("{label}node {}: a band below its box is closed", data.id));
            }
        }
        if (0..crate::slots::SIDES).any(|side| !hubs.exists[hubs.side_hub(node, side)]) {
            failures.push(format!("{label}node {}: no hub on a side", data.id));
        }
    }
}

/// The defects carry the whole score but the lower bound of area, rows and size and the best penalty of every label: on
/// the initial placements and on the saved layout with its own routes. The hubs of the saved layout cover its slot layout
/// except the nodes.
fn check_defects(
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: Option<&LayoutFile>,
    failures: &mut Vec<String>,
) {
    let context = EvaluationContext::new(graph, sizes, settings);
    let mut layouts: Vec<(String, Laying, Option<EvaluationSummary>)> = Vec::new();
    for seed in MOVE_SEEDS {
        if let Some(genes) = valid_placement(graph, seed, settings) {
            layouts.push((format!("seed {seed}"), genes, None));
        }
    }
    if let Some(layout) = layout {
        layouts.push(("layout".to_string(), Laying::from(layout.genes.clone()), None));
    }
    for (label, genes, saved) in layouts {
        let evaluation = evaluate(&context, &genes, saved.as_ref());
        if label == "layout" {
            check_hubs(graph, sizes, &evaluation.router.slots, &genes, "layout: ", failures);
        }
        let score = evaluation.score;
        let defects: f64 = score.defects.iter().map(|defect| defect.penalty).sum();
        if score.unattributed < 0.0 {
            failures.push(format!("{label}: negative lower bound of the score"));
        }
        if (score.total - defects - score.unattributed).abs() >= 1e-6 {
            failures.push(format!(
                "{label}: score {} is not defects {defects} + bound {}; terms {:?}",
                score.total, score.unattributed, score.parts
            ));
        }
        for defect in score.defects.iter().filter(|defect| defect.penalty <= 0.0) {
            failures.push(format!("{label}: defect {} without a penalty", defect.kind.name()));
        }
    }
}

/// Every move made for a defect and every compaction keeps the placement valid.
fn check_moves(graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, failures: &mut Vec<String>) {
    let context = EvaluationContext::new(graph, sizes, settings);
    let mut random = Random::new(5);
    for seed in MOVE_SEEDS {
        let Some(genes) = valid_placement(graph, seed, settings) else { continue };
        let summary = evaluate(&context, &genes, None).summary();
        let mut children = Vec::new();
        for defect in summary.score.defects.iter().take(6) {
            for _ in 0..4 {
                let moved = crate::placement::mutations::mutations_for_defect(graph, &genes, defect, &mut random, &settings.search);
                children.extend(moved.into_iter().map(|child| {
                    let mut normalized = child.clone();
                    normalized.normalize();
                    (child.operation.clone(), normalized)
                }));
            }
        }
        for child in crate::placement::mutations::compact_all_sides(graph, &genes, &settings.search, true) {
            children.push((child.operation.clone(), child));
        }
        for (operation, child) in children {
            if !placement_is_valid(graph, &child) {
                failures.push(format!("seed {seed}: move {operation} gave an invalid layout"));
                continue;
            }
            failures.extend(grid_failures(graph, &child).into_iter().map(|failure| format!("seed {seed}: move {operation}: {failure}")));
        }
    }
}

/// Settings of a short search limited by evaluations only: the result does not depend on machine load.
fn short_search(settings: &Settings, evaluations: usize, population: usize, children: usize, lineages: usize) -> Settings {
    let mut settings = settings.clone();
    settings.search.max_evaluations = evaluations;
    settings.search.initial_population = population;
    settings.search.children_per_generation = children;
    settings.search.lineages = lineages;
    settings.search.cpu_budget_seconds = f64::INFINITY;
    settings.search.wall_budget_seconds = f64::INFINITY;
    settings
}

/// Short searches: the cut-off by the label floor does not change the winner, the thread count does not change
/// it either, and the winner's geometry is sound.
fn check_search(
    loaded: &LoadedSpec,
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    failures: &mut Vec<String>,
    last_resort: &mut LastResorts,
) -> Result<(), String> {
    let same = |a: &crate::placement::evolution::SearchOutcome<crate::routing::evaluation::EvaluationSummary>, b: &crate::placement::evolution::SearchOutcome<crate::routing::evaluation::EvaluationSummary>| {
        a.best.score == b.best.score && a.best.genes.row == b.best.genes.row && a.best.genes.column == b.best.genes.column
    };
    // The searches evaluate as the search does (`Settings::for_search`); the winner is drawn as a picture is.
    let search_settings = settings.for_search();
    let pruning = short_search(&search_settings, 1500, 60, 150, 10);
    let pruned = EvaluationContext::new(graph, sizes, &pruning);
    let mut full = EvaluationContext::new(graph, sizes, &pruning);
    full.label_floor = f64::NEG_INFINITY;
    let with_pruning = search_layout(&pruned, None, &mut |_| {});
    let without = search_layout(&full, None, &mut |_| {});
    if !same(&with_pruning, &without) || with_pruning.trace.improvements.len() != without.trace.improvements.len() {
        failures.push("the cut-off by the label floor changes the winner of the search".to_string());
    }

    let mut threaded = short_search(&search_settings, 600, 40, 100, 8);
    threaded.search.threads = 1;
    let single = search_layout(&EvaluationContext::new(graph, sizes, &threaded), None, &mut |_| {});
    threaded.search.threads = 3;
    let parallel = search_layout(&EvaluationContext::new(graph, sizes, &threaded), None, &mut |_| {});
    if !same(&single, &parallel) {
        failures.push("the winner of the search depends on the thread count".to_string());
    }
    if single.best.score >= single.trace.improvements[0].score + crate::score::ROUNDING {
        failures.push("the search ends worse than it started".to_string());
    }

    // The winner of a short search is drawn as its picture is — its placement laid afresh (`lay::lay`) — and held
    // to the rules of a picture as a given layout is (`check_picture`).
    let name = "the winner of the search";
    let (laid, routes) = crate::routing::lay::lay(&EvaluationContext::new(graph, sizes, settings), &single.best.genes);
    let geometry = judge_picture(loaded, graph, sizes, settings, &laid, Some(&routes), name, failures, last_resort)?;
    if geometry.nodes.len() != loaded.spec.nodes.len() || geometry.edges.len() != loaded.spec.relations.len() {
        failures.push("the geometry lost a node or a relation".to_string());
    }
    for edge in &geometry.edges {
        if edge.points.windows(2).any(|pair| pair[0][0] != pair[1][0] && pair[0][1] != pair[1][1]) {
            failures.push(format!("geometry: diagonal segment in relation {}", edge.id));
        }
        for (point, id) in [(edge.points[0], &edge.from), (*edge.points.last().unwrap(), &edge.to)] {
            let Some(node) = geometry.nodes.iter().find(|node| &node.id == id) else {
                failures.push(format!("geometry: relation {} ends on an unknown node {id}", edge.id));
                continue;
            };
            let near = |a: f64, b: f64| (a - b).abs() < EPSILON;
            let on_side = (near(point[0], node.x) || near(point[0], node.x + node.width))
                && point[1] >= node.y - EPSILON
                && point[1] <= node.y + node.height + EPSILON
                || (near(point[1], node.y) || near(point[1], node.y + node.height))
                    && point[0] >= node.x - EPSILON
                    && point[0] <= node.x + node.width + EPSILON;
            if !on_side {
                failures.push(format!("geometry: end of relation {} is not on a side of node {}", edge.id, node.id));
            }
        }
        let Some(label) = &edge.label else { continue };
        let b = &label.text_box;
        for node in &geometry.nodes {
            if b.x < node.x + node.width && node.x < b.x + b.width && b.y < node.y + node.height && node.y < b.y + b.height {
                failures.push(format!("geometry: label of relation {} over node {}", edge.id, node.id));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus laid by hand in spite of the router's refusal is named: m3 and s5 share a stretch and no end;
    /// the fan's own m3 and m4 share their source, s5 and m4 their target.
    #[test]
    fn a_bus_is_named() {
        crate::routing::router::tests::bus_by_hand(|graph, router, [m3, m4, s5]| {
            for route in [m4, s5, m3] {
                router.commit(route);
            }
            let failures = bus_failures(graph, router);
            assert_eq!(failures.len(), 1, "{failures:?}");
            assert!(failures[0].starts_with("relations m3 and s5 share a piece"), "{failures:?}");
        });
    }
    use crate::spec::tests::spec_from_json;

    const PARTS: &str = r##"{
        "tags": [{"id":"pub","label":"public"},{"id":"crit","label":"critical","color":"#dc2626"},{"id":"night","label":"night shift"}],
        "nodes": [
            {"id":"desk","name":"Booking desk","description":"takes the bookings","tags":["pub","crit","night"],
             "children":[{"name":"Hold planner","description":"reserves hold space","type":"backend"},{"name":"Credit keeper"}]},
            {"id":"ledger","name":"Freight ledger","type":"database","tags":["crit"],"table":[["booking","uuid"],["berth","text"]]},
            {"id":"gate","name":"Customs gate","tags":["pub"]},
            {"id":"dock","name":"Dock"}
        ],
        "relations": [{"from":"desk","to":"ledger"},{"from":"gate","to":"desk"}]
    }"##;

    /// The nodes of the spec drawn at the common width, and the failures of their content.
    fn drawn(settings: &Settings) -> (Vec<crate::picture::NodeGeometry>, Vec<String>) {
        let spec = spec_from_json(PARTS);
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let failures = node_content_failures(&spec, &sizes, settings);
        let nodes = spec
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let (content, height) = (&sizes.node_content[index], sizes.node_box_height[index] as f64 * sizes.rail_pixels);
                let slot = if content.plain() { height } else { sizes.base_slot_pixels };
                let place = [0.0, 0.0, sizes.node_width_pixels, height];
                crate::drawing::geometry::node_geometry(node, &spec.tags, place, [slot, sizes.base_slot_pixels], sizes.name_fit, content, &sizes.content)
            })
            .collect();
        (nodes, failures)
    }

    #[test]
    fn content_of_children_and_tags_stands_whole_and_a_fault_is_named() {
        let settings = Settings::for_tests();
        let (nodes, failures) = drawn(&settings);
        assert!(failures.is_empty(), "{failures:?}");
        let sizes = crate::content::ContentSizes::of(&settings.sizes, &settings.tags);
        let bottom = settings.sizes.content_bottom_pixels;
        let faults = |fault: &dyn Fn(&mut Vec<crate::picture::NodeGeometry>)| {
            let mut broken = nodes.clone();
            fault(&mut broken);
            check_content(&broken, &sizes, bottom)
        };
        // A plate lifted onto the last child frame.
        let lifted = faults(&|nodes| {
            let frame = nodes[0].children.as_ref().unwrap().items.last().unwrap().y;
            nodes[0].tags.as_mut().unwrap().plates[0].y = frame;
        });
        assert!(lifted.iter().any(|failure| failure == "node desk: child \"Credit keeper\" overlaps tag pub"), "{lifted:?}");
        // A plate pushed past the right of its node.
        let pushed = faults(&|nodes| nodes[2].tags.as_mut().unwrap().plates[0].x += nodes[2].width);
        assert_eq!(pushed, ["node gate: tag pub leaves its node"]);
        // A label longer than its plate, a child name longer than its frame.
        let long = faults(&|nodes| {
            nodes[1].tags.as_mut().unwrap().plates[0].label.as_mut().unwrap().text = "critical for every launch".to_string();
            nodes[0].children.as_mut().unwrap().items[1].name.text = "Credit keeper of the whole orbital port".repeat(3);
        });
        assert!(long.contains(&"node ledger: tag crit: the label leaves its plate".to_string()), "{long:?}");
        assert!(long.iter().any(|failure| failure.ends_with("a text leaves its frame")), "{long:?}");
        // A plate over the rows of a table.
        let over = faults(&|nodes| {
            let table = nodes[1].table.as_ref().unwrap().y;
            nodes[1].tags.as_mut().unwrap().plates[0].y = table;
        });
        assert!(over.contains(&"node ledger: tag crit stands over the table".to_string()), "{over:?}");
    }
}
