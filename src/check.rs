//! Self-check of the engine on given specs: invariants of the initial placement, the routes, the hubs, the frames,
//! the score and the moves. With a search — the winner does not depend on the cut-off or on the thread count, and
//! its geometry is sound. On a Gantt chart — that nothing of it overlaps and every label is whole. A broken
//! invariant is a bug of the engine, not of the spec.

use crate::evaluation::{EvaluationContext, EvaluationSummary, evaluate};
use crate::evolution::search_layout;
use crate::files::LayoutFile;
use crate::flows::{FlowItem, FlowKind};
use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::hubs::HubGraph;
use crate::placement::{initial_placement, placement_is_valid};
use crate::random::Random;
use crate::settings::Settings;
use crate::sizes::{CellRect, RailSizes};
use crate::spec::LoadedSpec;
use serde::Serialize;
use std::path::Path;

/// Seeds of the initial placements that are routed and scored.
const ROUTED_SEEDS: std::ops::RangeInclusive<u32> = 1..=3;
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
}

pub struct CheckRequest<'a> {
    pub spec_file: &'a Path,
    pub settings: &'a Settings,
    /// Number of initial placements to build, seeds from 1.
    pub placements: u32,
    /// A saved layout whose defects must add up to its score like those of the initial placements.
    pub layout: Option<&'a Path>,
    /// Only the initial placements: nothing is routed or scored.
    pub placements_only: bool,
    /// Also run the short searches.
    pub search: bool,
}

pub fn run_check(request: &CheckRequest) -> Result<CheckReport, String> {
    let settings = request.settings;
    // A Gantt chart has no placements, routes or searches: its geometry is built and held to the rules of a neat
    // chart.
    let loaded = crate::spec::load_spec(request.spec_file)?;
    if loaded.spec.is_gantt() {
        let (geometry, _) = crate::gantt::build_gantt(&loaded.spec, &loaded.spec_hash, settings, crate::gantt::today_utc())?;
        return Ok(CheckReport {
            spec: request.spec_file.display().to_string(),
            placements: 0,
            valid_placements: 0,
            rigid_groups: 0,
            failures: crate::gantt::check(&loaded.spec, &geometry, &settings.gantt),
        });
    }
    let (loaded, graph, sizes) = crate::pipeline::prepared(request.spec_file, settings)?;
    let mut failures = Vec::new();
    let valid_placements = check_placements(&graph, settings, request.placements, &mut failures);
    check_repair(&graph, settings, &mut failures);
    if !request.placements_only {
        check_frames(&graph, &sizes, &mut failures);
        check_routes_and_hubs(&graph, &sizes, settings, &mut failures);
        let mut layout: Option<LayoutFile> = request.layout.map(crate::files::read_layout).transpose()?;
        if let Some(layout) = &mut layout {
            layout.adopt_recorded_split(&graph);
            graph.restore_covered(&mut layout.genes);
            if !placement_is_valid(&graph, &layout.genes) {
                failures.push("layout: the cells are not a valid placement".to_string());
            }
        }
        check_defects(&graph, &sizes, settings, layout.as_ref(), &mut failures);
        check_moves(&graph, &sizes, settings, &mut failures);
        if request.search {
            check_search(&loaded, &graph, &sizes, settings, &mut failures)?;
        }
    }
    Ok(CheckReport {
        spec: request.spec_file.display().to_string(),
        placements: request.placements,
        valid_placements,
        rigid_groups: graph.strict_groups,
        failures,
    })
}

/// Every initial placement stretches `same_size` flow containers to one size; a valid one keeps the order of the
/// flows and the cells of the rigid groups. Returns the number of valid placements.
fn check_placements(graph: &DiagramGraph, settings: &Settings, count: u32, failures: &mut Vec<String>) -> u32 {
    let mut valid = 0;
    for seed in 1..=count {
        let genes = initial_placement(graph, seed, &settings.placement);
        let rects = crate::flows::container_rects(graph, &genes);
        for (index, flow) in graph.flows.iter().enumerate().filter(|(_, flow)| flow.same_size) {
            let members: Vec<&CellRect> = flow
                .items
                .iter()
                .filter_map(|item| match *item {
                    FlowItem::Container(container) => Some(&rects[container]),
                    FlowItem::Node(_) => None,
                })
                .collect();
            let same = members.windows(2).all(|pair| {
                let (a, b) = (pair[0], pair[1]);
                let rows = a.first_row == b.first_row && a.last_row == b.last_row;
                let columns = a.first_column == b.first_column && a.last_column == b.last_column;
                match crate::flows::kind_of(graph, &genes, index) {
                    FlowKind::LeftToRight => rows,
                    FlowKind::TopToBottom => columns,
                    _ => {
                        a.last_row - a.first_row == b.last_row - b.first_row
                            && a.last_column - a.first_column == b.last_column - b.first_column
                    }
                }
            });
            if !same {
                failures.push(format!("seed {seed}: containers of flow {} differ in size", flow.id));
            }
        }
        if !placement_is_valid(graph, &genes) {
            continue;
        }
        valid += 1;
        let placed = vec![true; graph.nodes.len()];
        let rects: Vec<Option<CellRect>> = rects.into_iter().map(Some).collect();
        if !crate::flows::flows_valid_among(graph, &genes, &rects, &placed) {
            failures.push(format!("seed {seed}: a valid placement breaks the order of a flow"));
        }
        if !crate::flows::rigid_groups_hold(graph, &genes) {
            failures.push(format!("seed {seed}: a valid placement breaks a rigid group"));
        }
    }
    valid
}

/// The initial placement of a seed, normalized; None when it is invalid: the search drops such a placement too.
fn valid_placement(graph: &DiagramGraph, seed: u32, settings: &Settings) -> Option<Genes> {
    let mut genes = initial_placement(graph, seed, &settings.placement);
    genes.normalize();
    placement_is_valid(graph, &genes).then_some(genes)
}

/// Repair puts a broken rigid group back as a whole.
fn check_repair(graph: &DiagramGraph, settings: &Settings, failures: &mut Vec<String>) {
    let Some(group) = graph.rigid_groups[..graph.strict_groups].iter().find(|group| group.nodes.len() > 1) else {
        return;
    };
    // The last item of the group leaves it; the cells it covers stay behind.
    let last = group.nodes.iter().rposition(|&node| node < graph.real_nodes).expect("a group has nodes of the spec");
    let mut genes = initial_placement(graph, 1, &settings.placement);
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

/// The frame title sits in the corner under the top padding; the bottoms of nested frames stand apart.
fn check_frames(graph: &DiagramGraph, sizes: &RailSizes, failures: &mut Vec<String>) {
    let offsets = sizes.frame_offsets(graph, &[], None);
    let inset = crate::text::FRAME_TITLE_INSET;
    for (container, offset) in graph.containers.iter().zip(&offsets) {
        if offset.title_dy != inset / sizes.rail_pixels {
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

/// Routes of the initial placements are orthogonal and end on the sides of their nodes, the relations of strict
/// fans on the fans' sides; an unchanged child
/// repeats the score; the hubs of the first placement cover the grid except the nodes.
fn check_routes_and_hubs(graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, failures: &mut Vec<String>) {
    let context = EvaluationContext::new(graph, sizes, settings);
    for seed in ROUTED_SEEDS {
        let Some(genes) = valid_placement(graph, seed, settings) else { continue };
        let evaluation = evaluate(&context, &genes, None);
        if !evaluation.score.total.is_finite() {
            failures.push(format!("seed {seed}: the score is not a number"));
        }
        let grid = &evaluation.router.grid;
        // Frames keep apart by the grid itself: the score does not price a contact. The bottom of a nested frame may
        // lie next to the bottom of its parent.
        for (index, first) in grid.frame_rects.iter().enumerate() {
            for second in &grid.frame_rects[index + 1..] {
                let (a, b) = (first.container, second.container);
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
            if settings.routing.strict_sides
                && let Some(avoided) = crate::flows::strict_avoided_sides(graph, &genes, route.edge)
                && (avoided.outgoing.contains(&route.source_side) || avoided.incoming.contains(&route.target_side))
            {
                failures.push(format!("seed {seed}: relation {} of a strict fan is off the fan's sides", edge.id));
            }
            for (point, node) in [(route.points[0], edge.source), (*route.points.last().unwrap(), edge.target)] {
                let node_box = grid.node_boxes[node];
                let (x, y) = (point.0 as f64, point.1 as f64);
                let on_vertical_side = (x == node_box.x0 || x == node_box.x1) && y >= node_box.y0 && y <= node_box.y1;
                let on_horizontal_side = (y == node_box.y0 || y == node_box.y1) && x >= node_box.x0 && x <= node_box.x1;
                if !on_vertical_side && !on_horizontal_side {
                    failures.push(format!("seed {seed}: end of relation {} is not on a node side", edge.id));
                }
            }
        }
        // Unrouted relations are searched anew by the child in a different setting, so the comparison runs only
        // when all are routed.
        if evaluation.failed_edges.is_empty() {
            // The child has the genes of the kept layout: with the relations its routing split at their source.
            let mut kept = genes.clone();
            kept.split_at_source.clone_from(&evaluation.split_at_source);
            let again = evaluate(&context, &kept, Some(&evaluation.summary()));
            if again.score.total != evaluation.score.total {
                failures.push(format!("seed {seed}: an unchanged child gets a different score"));
            }
        }
        if seed == *ROUTED_SEEDS.start() {
            check_hubs(graph, sizes, grid, &genes, "", failures);
        }
    }
}

/// The hubs cover the grid except the nodes: a node takes the hubs of the cells it covers and of the corridors
/// between them, and has a hub on every side.
fn check_hubs(
    graph: &DiagramGraph,
    sizes: &RailSizes,
    grid: &crate::grid::RailGrid,
    genes: &Genes,
    label: &str,
    failures: &mut Vec<String>,
) {
    let hubs = HubGraph::build(
        grid,
        sizes.node_width,
        sizes.node_height,
        sizes.min_run,
        (0..graph.real_nodes)
            .map(|node| (genes.column[node] as usize, genes.row[node] as usize, sizes.span_of(node) as usize)),
    );
    let (columns, rows) = (grid.column_starts.len(), grid.row_starts.len());
    if hubs.vertical.len() != 2 * columns + 1 || hubs.horizontal.len() != 2 * rows + 1 {
        failures.push(format!("{label}hub lanes do not match the grid"));
    }
    let existing = hubs.exists.iter().filter(|&&exists| exists).count();
    // A node of k rows takes the hubs of its k cells and of the k − 1 corridors between them.
    let taken: usize = (0..graph.real_nodes).map(|node| 2 * sizes.span_of(node) as usize - 1).sum();
    if existing != hubs.hub_count() - taken {
        failures.push(format!("{label}hubs do not cover the grid except the nodes"));
    }
    for (node, data) in graph.nodes.iter().enumerate().take(graph.real_nodes) {
        let node_box = grid.node_boxes[node];
        // A tall box may end above the bottom of its span: the hubs it takes lie within the span.
        let last_row = genes.row[node] as usize + sizes.span_of(node) as usize - 1;
        let span_bottom = (grid.row_starts[last_row] + sizes.node_height) as f64;
        let (i, j) = hubs.node_cells[node];
        for j in j..j + 2 * sizes.span_of(node) as usize - 1 {
            let hub = i + j * hubs.width();
            let (x, y) = hubs.center(hub);
            let inside =
                x as f64 > node_box.x0 && (x as f64) < node_box.x1 && y as f64 > node_box.y0 && (y as f64) < span_bottom;
            if hubs.exists[hub] || !inside {
                failures.push(format!("{label}node {}: its hub is open or off its centre", data.id));
            }
        }
        if (0..4).any(|side| !hubs.exists[hubs.side_hub(node, side)]) {
            failures.push(format!("{label}node {}: no hub on a side", data.id));
        }
    }
}

/// With complete defects the defects carry the whole score but the lower bound of area, rows and size: on the
/// initial placements and on the saved layout with its own routes. The hubs of the saved layout cover its grid
/// except the nodes.
fn check_defects(
    graph: &DiagramGraph,
    sizes: &RailSizes,
    settings: &Settings,
    layout: Option<&LayoutFile>,
    failures: &mut Vec<String>,
) {
    let mut settings = settings.clone();
    settings.score.complete_defects = true;
    let context = EvaluationContext::new(graph, sizes, &settings);
    let mut layouts: Vec<(String, Genes, Option<EvaluationSummary>)> = Vec::new();
    for seed in MOVE_SEEDS {
        if let Some(genes) = valid_placement(graph, seed, &settings) {
            layouts.push((format!("seed {seed}"), genes, None));
        }
    }
    if let Some(layout) = layout {
        let saved = layout.routing.as_ref().map(|record| EvaluationSummary::from_routing_record(graph, record));
        layouts.push(("layout".to_string(), layout.genes.clone(), saved));
    }
    for (label, genes, saved) in layouts {
        let evaluation = evaluate(&context, &genes, saved.as_ref());
        if label == "layout" {
            check_hubs(graph, sizes, &evaluation.router.grid, &genes, "layout: ", failures);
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

/// Every move made for a defect and every compaction keeps the placement valid, with either set of defects.
fn check_moves(graph: &DiagramGraph, sizes: &RailSizes, settings: &Settings, failures: &mut Vec<String>) {
    for complete in [false, true] {
        let mut settings = settings.clone();
        settings.score.complete_defects = complete;
        let context = EvaluationContext::new(graph, sizes, &settings);
        let mut random = Random::new(5);
        for seed in MOVE_SEEDS {
            let Some(genes) = valid_placement(graph, seed, &settings) else { continue };
            let summary = evaluate(&context, &genes, None).summary();
            let mut children = Vec::new();
            for defect in summary.score.defects.iter().take(6) {
                for _ in 0..4 {
                    let moved = crate::mutations::mutations_for_defect(graph, &genes, &summary, defect, &mut random, &settings.search);
                    children.extend(moved.into_iter().map(|child| {
                        let mut normalized = child.clone();
                        normalized.normalize();
                        (child.operation, normalized)
                    }));
                }
            }
            for child in crate::mutations::compact_all_sides(graph, &genes, &settings.search, true) {
                children.push((child.operation.clone(), child));
            }
            for (operation, child) in children {
                if !placement_is_valid(graph, &child) {
                    failures.push(format!("seed {seed}: move {operation} gave an invalid layout"));
                }
            }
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
) -> Result<(), String> {
    let same = |a: &crate::evolution::SearchOutcome, b: &crate::evolution::SearchOutcome| {
        a.best.score == b.best.score && a.best.genes.row == b.best.genes.row && a.best.genes.column == b.best.genes.column
    };
    let pruning = short_search(settings, 1500, 60, 150, 10);
    let pruned = EvaluationContext::new(graph, sizes, &pruning);
    let mut full = EvaluationContext::new(graph, sizes, &pruning);
    full.label_floor = f64::NEG_INFINITY;
    let with_pruning = search_layout(&pruned, None, &mut |_| {});
    let without = search_layout(&full, None, &mut |_| {});
    if !same(&with_pruning, &without) || with_pruning.trace.improvements.len() != without.trace.improvements.len() {
        failures.push("the cut-off by the label floor changes the winner of the search".to_string());
    }

    let mut threaded = short_search(settings, 600, 40, 100, 8);
    threaded.search.threads = 1;
    let single = search_layout(&EvaluationContext::new(graph, sizes, &threaded), None, &mut |_| {});
    threaded.search.threads = 3;
    let parallel = search_layout(&EvaluationContext::new(graph, sizes, &threaded), None, &mut |_| {});
    if !same(&single, &parallel) {
        failures.push("the winner of the search depends on the thread count".to_string());
    }
    if single.best.score >= single.trace.improvements[0].score + 1e-9 {
        failures.push("the search ends worse than it started".to_string());
    }

    let (geometry, _) =
        crate::pipeline::geometry_of(loaded, graph, sizes, &threaded, &single.best.genes, Some(&single.best.summary))?;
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
            let near = |a: f64, b: f64| (a - b).abs() < 0.01;
            let on_side = (near(point[0], node.x) || near(point[0], node.x + node.width))
                && point[1] >= node.y - 0.01
                && point[1] <= node.y + node.height + 0.01
                || (near(point[1], node.y) || near(point[1], node.y + node.height))
                    && point[0] >= node.x - 0.01
                    && point[0] <= node.x + node.width + 0.01;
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
