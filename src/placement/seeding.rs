//! Initial placement of nodes on slots: structural, highly random, deliberately sparse.
//! A container is a block of slots; its members and nested blocks are laid out the same way inside.
//! Columns follow flow layers; column order, empty slots and fan block orientation are random.
//! The cells of the author's grid stand as a matrix in the order of its rows and columns.
//! The placement validity check lives here too.

use crate::blocks::{block_slots_valid, is_block};
use crate::slots::Axis;
use crate::flows::{CONCRETE_KINDS, FlowItem, FlowKind, item_nodes};
use crate::genes::{Genes, Laying};
use crate::graph::{DiagramGraph, FanDirection};
use crate::grid::{BandSpan, GridArea};
use crate::random::Random;
use crate::settings::{PlacementSettings, QuickSettings};
use std::collections::BTreeMap;
use crate::hashing::{HashMap, HashSet};
use crate::genes::squeeze_empty_lines;

/// Placement layers: sources on the left, targets on the right. Fan block targets share a layer:
/// as a column — the one after the shared node (or before it for an incoming fan), as a row — the shared node's layer.
/// Other nodes are pulled right so that relations between different components go left to right.
/// The quick placement, and a share of the random ones (`placement.story_cycle_share`), lay a cycle out in the order of
/// its story instead (`story_back_edges`); with `through_flows` a cycle through an item of a flow too.
fn placement_layers(
    graph: &DiagramGraph,
    fan_orientation: &[Option<Axis>],
    story_cycles: bool,
    through_flows: bool,
) -> Vec<i32> {
    let node_count = graph.nodes.len();
    let mut layer = graph.flow_layer.clone();
    let mut fixed = vec![false; node_count];
    let flow_edges: Vec<usize> = (0..graph.edges.len())
        .filter(|&edge| graph.edges[edge].primary || !graph.has_primary_edges)
        .collect();
    let back = if story_cycles { story_back_edges(graph, &flow_edges) } else { HashSet::default() };
    // A cycle through an item of a flow keeps its one layer — the flow places its items itself —, but with
    // `through_flows`: then only the relations that close it are left out, and its other nodes follow the items. It is
    // never a ring.
    let mut flow_cycle = vec![false; node_count];
    if story_cycles {
        for flow in &graph.flows {
            for &item in &flow.items {
                for node in item_nodes(graph, item) {
                    flow_cycle[graph.component_of_node[node]] = true;
                }
            }
        }
    }
    let mut oriented_fans: Vec<usize> = (0..graph.fans.len())
        .filter(|&fan| fan_orientation[fan].is_some())
        .collect();
    oriented_fans.sort_by_key(|&fan| layer[graph.fans[fan].common_node]);
    // Rings: a member of a fan block takes the fan's layer, so a cycle through one is no ring.
    let in_block: HashSet<usize> = oriented_fans.iter().flat_map(|&fan| graph.fans[fan].members.iter().copied()).collect();
    let rings: Vec<Vec<(usize, i32)>> = if story_cycles {
        story_rings(graph, &flow_edges, &back, &flow_cycle)
            .into_iter()
            .filter(|ring| ring.iter().all(|(node, _)| !in_block.contains(node)))
            .collect()
    } else {
        Vec::new()
    };
    let ring_of: HashSet<usize> = rings.iter().map(|ring| graph.component_of_node[ring[0].0]).collect();
    let relax = |layer: &mut Vec<i32>, fixed: &[bool]| {
        for _ in 0..node_count {
            let mut changed = false;
            for &index in &flow_edges {
                let edge = &graph.edges[index];
                let component = graph.component_of_node[edge.source];
                let cycle = component == graph.component_of_node[edge.target];
                let story = story_cycles && (through_flows || !flow_cycle[component]);
                let kept = if story { back.contains(&index) || (cycle && ring_of.contains(&component)) } else { cycle };
                if fixed[edge.target] || kept {
                    continue;
                }
                if layer[edge.target] < layer[edge.source] + 1 {
                    layer[edge.target] = layer[edge.source] + 1;
                    changed = true;
                }
            }
            // A ring keeps the offsets of its members from its first: the one pushed furthest sets them all.
            for ring in &rings {
                let base = ring.iter().map(|&(node, offset)| layer[node] - offset).max().unwrap_or(0);
                for &(node, offset) in ring {
                    if layer[node] != base + offset {
                        layer[node] = base + offset;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    };
    for fan in oriented_fans {
        relax(&mut layer, &fixed);
        let base = layer[graph.fans[fan].common_node];
        let target = match (fan_orientation[fan], graph.fans[fan].direction) {
            (Some(Axis::Right), _) => base,
            (_, FanDirection::Outgoing) => base + 1,
            (_, FanDirection::Incoming) => base - 1,
        };
        for &member in &graph.fans[fan].members {
            layer[member] = target;
            fixed[member] = true;
        }
    }
    relax(&mut layer, &fixed);
    // A covered slot stands in the layer of its node.
    for node in 0..graph.real_nodes {
        for slot in graph.covered_slots(node) {
            layer[slot] = layer[node];
        }
    }
    let minimum = *layer.iter().min().unwrap_or(&0);
    layer.iter().map(|value| value - minimum).collect()
}

/// The relations that close a cycle in the order of the story; the quick placement leaves them out of its layers, so
/// the rest of a cycle runs left to right step by step instead of standing in one layer. The story is the step numbers
/// — the number a label, or its fan's label, starts with —, then the order of the spec. A depth-first walk over the
/// relations that set the layers takes the relations out of a node in that order; it starts at the nodes none of them
/// enters, by the first step out of them, then in the order of the spec, then at the rest the same way; a relation into
/// a node the walk is still inside closes a cycle. A cycle through an item of a flow stands in one layer, as before: the
/// flow places its items itself.
pub(crate) fn story_back_edges(graph: &DiagramGraph, flow_edges: &[usize]) -> HashSet<usize> {
    let step = |index: usize| {
        let edge = &graph.edges[index];
        let label = edge.label.as_deref().or_else(|| edge.fan.and_then(|fan| graph.fans[fan].label.as_deref()));
        label
            .and_then(|label| crate::text::step_number(label.lines().next().unwrap_or_default()))
            .and_then(|number| number.trim_end_matches('.').parse::<u32>().ok())
            .unwrap_or(u32::MAX)
    };
    let node_count = graph.nodes.len();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    let mut entered = vec![false; node_count];
    for &index in flow_edges {
        out[graph.edges[index].source].push(index);
        entered[graph.edges[index].target] = true;
    }
    for edges in &mut out {
        edges.sort_by_key(|&index| (step(index), index));
    }
    let mut starts: Vec<usize> = (0..node_count).collect();
    starts.sort_by_key(|&node| (entered[node], out[node].first().map_or(u32::MAX, |&index| step(index)), node));
    // The walk: not met, inside, done.
    let (unmet, inside, done) = (0u8, 1u8, 2u8);
    let mut state = vec![unmet; node_count];
    let mut back = HashSet::default();
    for start in starts {
        if state[start] != unmet {
            continue;
        }
        state[start] = inside;
        let mut stack = vec![(start, 0)];
        while let Some(top) = stack.last_mut() {
            let (node, next) = *top;
            let Some(&index) = out[node].get(next) else {
                state[node] = done;
                stack.pop();
                continue;
            };
            top.1 += 1;
            let target = graph.edges[index].target;
            if state[target] == unmet {
                state[target] = inside;
                stack.push((target, 0));
            } else if state[target] == inside {
                back.insert(index);
            }
        }
    }
    back
}

/// The simple cycles of three nodes or more laid as rings: the first half of a cycle's story runs right along one row,
/// the rest comes back under it, its last node under the second, so the cycle closes in a loop instead of a line as
/// long as the cycle. A simple cycle is a component of as many relations among its nodes as it has nodes; its story
/// starts where the relation that closes it (`story_back_edges`) ends. Each ring is its nodes with their layer offsets
/// from the first; a cycle through an item of a flow is none.
fn story_rings(graph: &DiagramGraph, flow_edges: &[usize], back: &HashSet<usize>, flow_cycle: &[bool]) -> Vec<Vec<(usize, i32)>> {
    const SHORTEST_RING: usize = 3;
    let mut inside: Vec<Vec<usize>> = vec![Vec::new(); graph.component_sizes.len()];
    for &index in flow_edges {
        let edge = &graph.edges[index];
        let component = graph.component_of_node[edge.source];
        if edge.source != edge.target && component == graph.component_of_node[edge.target] {
            inside[component].push(index);
        }
    }
    let mut rings = Vec::new();
    for (component, edges) in inside.iter().enumerate() {
        let size = graph.component_sizes[component];
        if flow_cycle[component] || size < SHORTEST_RING || edges.len() != size {
            continue;
        }
        let Some(&closing) = edges.iter().find(|index| back.contains(index)) else { continue };
        let start = graph.edges[closing].target;
        let mut path = vec![start];
        while let Some(&next) = edges.iter().find(|&&index| graph.edges[index].source == *path.last().expect("a node")) {
            let target = graph.edges[next].target;
            if target == start || path.contains(&target) {
                break;
            }
            path.push(target);
        }
        if path.len() != size {
            continue;
        }
        let top = size.div_ceil(2);
        rings.push(
            path.into_iter()
                .enumerate()
                .map(|(at, node)| (node, if at < top { at as i32 } else { (2 * top - 1 - at) as i32 }))
                .collect(),
        );
    }
    rings
}

/// Main path: the longest chain of main relations going forward over flow layers. Empty if shorter than two relations.
fn main_path(graph: &DiagramGraph) -> Vec<usize> {
    let layer = &graph.flow_layer;
    let mut order: Vec<usize> = (0..graph.nodes.len()).collect();
    order.sort_by_key(|&node| layer[node]);
    let mut length = vec![0usize; graph.nodes.len()];
    let mut previous: Vec<Option<usize>> = vec![None; graph.nodes.len()];
    for &node in &order {
        for &edge in &graph.outgoing_edges[node] {
            let edge = &graph.edges[edge];
            if edge.primary && layer[edge.target] > layer[node] && length[node] + 1 > length[edge.target] {
                length[edge.target] = length[node] + 1;
                previous[edge.target] = Some(node);
            }
        }
    }
    let Some(end) = (0..graph.nodes.len()).max_by_key(|&node| (length[node], std::cmp::Reverse(node))) else {
        return Vec::new();
    };
    if length[end] < 2 {
        return Vec::new();
    }
    let mut path = vec![end];
    while let Some(node) = previous[*path.last().expect("path is not empty")] {
        path.push(node);
    }
    path.reverse();
    path
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ColumnAlignment {
    Top,
    Center,
    Jitter,
}

struct PlacementStyle {
    sparse_chance: f64,
    alignment: ColumnAlignment,
    /// The axis the members of a fan block follow one another along: `Down` — a column, `Right` — a row.
    fan_orientation: Vec<Option<Axis>>,
    /// Fan as a row: +1 — below the shared node, -1 — above.
    fan_row_side: Vec<f64>,
    /// Kind of each flow in this placement.
    flow_kinds: Vec<FlowKind>,
    /// Frames of one parent get one size: the smaller ones are stretched with empty slots.
    uniform_frames: bool,
    /// The quick placement: no chance at all, rows by the neighbours, wide groups folded into bands.
    quick: Option<QuickStyle>,
}

/// One variant of the quick placement: the choices no rule settles, tried side by side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuickVariant {
    /// The most bands a group is folded into, as evenly wide as its columns allow; 1 — no group is folded; 0 — as many
    /// as the width of the group asks for, each band filled up to that width.
    pub max_bands: usize,
    /// The kind every `auto` flow takes; None — down when the flow is longer than the picture is wide, else right.
    pub auto_flow: Option<FlowKind>,
    /// Every frame with no frames inside stands transposed: its layers run down, not to the right.
    pub transpose_frames: bool,
}

#[derive(Clone)]
struct QuickStyle {
    settings: QuickSettings,
    variant: QuickVariant,
    /// The sweeps of the rows take the noise of the random placement (`quick_placement_drawn`); else none.
    noisy: bool,
}

/// Block of items: size in slots and node slots relative to the top-left corner.
#[derive(Clone)]
struct Unit {
    width: i32,
    height: i32,
    slots: Vec<(usize, i32, i32)>,
    layer: f64,
    order_key: f64,
    nodes: Vec<usize>,
    /// A fan as a row sticks to its shared node.
    glued: bool,
    /// Block — a single node outside containers.
    single_node: Option<usize>,
    /// Block — a whole container.
    container: Option<usize>,
}

/// Initial placement from a seed: node slots, other genes at defaults.
pub fn initial_placement(graph: &DiagramGraph, seed: u32, settings: &PlacementSettings) -> Genes {
    let (genes, uniform_frames) = build_placement(graph, seed, settings, true, None);
    if !uniform_frames || placement_is_valid(graph, &genes) {
        return genes;
    }
    // A reshaped frame may still break the placement: it is then built again with the frames as they are.
    build_placement(graph, seed, settings, false, None).0
}

/// The placement of the quick mode: no chance decides anything. Items keep the order of the spec, then sweeps of
/// neighbour barycentres order every column; each item stands at the row of its neighbours where it is free; a group
/// wider than its share of a square-ish picture is folded into bands; fans stand as columns; an `auto` flow runs
/// down when it is longer than the picture is wide.
pub fn quick_placement(
    graph: &DiagramGraph,
    seed: u32,
    settings: &PlacementSettings,
    quick: &QuickSettings,
    variant: QuickVariant,
) -> Genes {
    let style = QuickStyle { settings: quick.clone(), variant, noisy: false };
    squeezed(graph, build_placement(graph, seed, settings, false, Some(&style)).0)
}

/// Rows and columns no node stands in are dropped, where the placement stays valid without them.
fn squeezed(graph: &DiagramGraph, genes: Genes) -> Genes {
    let mut squeezed = genes.clone();
    squeezed.row = squeeze_empty_lines(&genes.row);
    squeezed.column = squeeze_empty_lines(&genes.column);
    if placement_is_valid(graph, &squeezed) { squeezed } else { genes }
}

/// The quick placement with its forks drawn from `seed` (`search.quick_drawn_share`): the variant — the bands, the
/// kind of the auto flows, frames transposed —, cycles in the order of their story or not, the weight of a chain's row
/// between 1 and `quick.chain_weight`, and the noise of the random placement in the sweeps of the rows.
pub fn quick_placement_drawn(graph: &DiagramGraph, seed: u32, settings: &PlacementSettings, quick: &QuickSettings) -> Genes {
    let mut random = Random::new(seed);
    let mut drawn = quick.clone();
    drawn.story_cycles = quick.story_cycles && random.chance(0.5);
    drawn.chain_weight = 1.0 + random.next_fraction() * (quick.chain_weight - 1.0).max(0.0);
    let bands: Vec<usize> = (0..=quick.max_bands).filter(|&bands| bands != 0 || quick.filled_bands).collect();
    let auto = graph.flows.iter().any(|flow| flow.kind == FlowKind::Auto);
    let variant = QuickVariant {
        max_bands: bands.get(random.below(bands.len().max(1))).copied().unwrap_or(1),
        auto_flow: auto.then(|| *random.pick(&[FlowKind::LeftToRight, FlowKind::TopToBottom])),
        transpose_frames: !graph.containers.is_empty() && random.chance(0.5),
    };
    let style = QuickStyle { settings: drawn, variant, noisy: true };
    squeezed(graph, build_placement(graph, random.fork_seed(), settings, false, Some(&style)).0)
}

/// The number of columns a group of this many slots aims at: the width of a picture that is not much wider than tall,
/// slots being wider than tall.
fn quick_width(quick: &QuickSettings, slots: f64) -> i32 {
    ((quick.width_per_slot * slots).sqrt().ceil() as i32).max(quick.min_width)
}

/// The placement and whether frames of one parent were given one size in it.
fn build_placement(
    graph: &DiagramGraph,
    seed: u32,
    settings: &PlacementSettings,
    allow_uniform: bool,
    quick_style: Option<&QuickStyle>,
) -> (Genes, bool) {
    let quick = quick_style.map(|style| &style.settings);
    let mut random = Random::new(seed);
    // Temporary fans: a random part of the candidates stands as blocks in this placement only. The genes, routing
    // and score know only the spec fans, so a temporary fan gets neither the costs nor the gains of a fan.
    let original = graph;
    let with_temporary_fans;
    let graph = if graph.free_fans.is_empty() || settings.temporary_fan_chance <= 0.0 || quick.is_some() {
        graph
    } else {
        let mut extended = graph.clone();
        for fan in &graph.free_fans {
            if random.chance(settings.temporary_fan_chance) {
                extended.fans.push(fan.clone());
            }
        }
        with_temporary_fans = extended;
        &with_temporary_fans
    };
    // Flow nodes: a fan with such targets does not become a block, otherwise the flow chain would not assemble.
    let flow_nodes: HashSet<usize> = graph
        .flows
        .iter()
        .flat_map(|flow| flow.items.iter())
        .filter_map(|item| match *item {
            FlowItem::Node(node) => Some(node),
            FlowItem::Container(_) => None,
        })
        .collect();
    // Main path in one line: its nodes (and the containers holding them) go first in their columns, the columns
    // are aligned to the top and have no empty slots above, so the path stands in one row. A fan block with a target
    // on the path would pull the path apart: such fans start split, the search may join them later.
    // A diagram with flows keeps their order instead: the two would pull blocks in different directions.
    let spine: HashSet<usize> = if settings.main_path_chance > 0.0
        && quick.is_none()
        && graph.flows.is_empty()
        && random.chance(settings.main_path_chance)
    {
        main_path(graph).into_iter().collect()
    } else {
        HashSet::default()
    };
    let on_spine = |fan: &crate::graph::Fan| fan.members.iter().any(|member| spine.contains(member));
    let fan_orientation: Vec<Option<Axis>> = graph
        .fans
        .iter()
        .map(|fan| {
            if !fan.blockable || fan.members.iter().any(|member| flow_nodes.contains(member)) || on_spine(fan) {
                return None;
            }
            let same_container =
                graph.nodes[fan.common_node].container == graph.nodes[fan.members[0]].container;
            if same_container
                && quick.is_none()
                && fan.members.len() <= settings.fan_row_max
                && random.chance(settings.fan_row_chance)
            {
                Some(Axis::Right)
            } else {
                Some(Axis::Down)
            }
        })
        .collect();
    let fan_row_side: Vec<f64> = graph
        .fans
        .iter()
        .map(|fan| {
            let down = if fan.direction == FanDirection::Outgoing {
                1.0
            } else {
                -1.0
            };
            if random.chance(settings.fan_below_chance) {
                down
            } else {
                -down
            }
        })
        .collect();
    // Cycles in the order of their story: quick's own fork, or a share of the random placements; with that share above
    // 0 a cycle through an item of a flow follows its story too. A number is drawn only for a diagram with a cycle and
    // a share above 0: other placements stay as they were.
    let has_cycle = (0..graph.edges.len()).any(|edge| graph.edge_inside_cycle(edge));
    let story_cycles = match quick {
        Some(quick) => quick.story_cycles,
        None => settings.story_cycle_share > 0.0 && has_cycle && random.chance(settings.story_cycle_share),
    };
    let layer = placement_layers(graph, &fan_orientation, story_cycles, settings.story_cycle_share > 0.0);
    // Flow kind: set by the spec; for auto — a random concrete one, the search changes it later. The quick placement
    // runs an auto flow down when it is longer than the picture is wide, else to the right.
    let picture_width = quick.map(|quick| quick_width(quick, graph.real_nodes as f64));
    let flow_kinds: Vec<FlowKind> = graph
        .flows
        .iter()
        .map(|flow| match (flow.kind, picture_width, quick_style.and_then(|style| style.variant.auto_flow)) {
            (FlowKind::Auto, Some(_), Some(kind)) => kind,
            (FlowKind::Auto, Some(width), None) if flow.items.len() as i32 > width => FlowKind::TopToBottom,
            (FlowKind::Auto, Some(_), None) => FlowKind::LeftToRight,
            (FlowKind::Auto, None, _) => *random.pick(&CONCRETE_KINDS),
            (kind, _, _) => kind,
        })
        .collect();
    let sparse_chance = settings.sparse_chance[0]
        + random.next_fraction() * (settings.sparse_chance[1] - settings.sparse_chance[0]);
    let alignment = *random.pick(&[
        ColumnAlignment::Top,
        ColumnAlignment::Center,
        ColumnAlignment::Jitter,
    ]);
    let (sparse_chance, alignment) = if spine.is_empty() && quick.is_none() {
        (sparse_chance, alignment)
    } else {
        (0.0, ColumnAlignment::Top)
    };
    // Frames of one parent get one size in a share of placements; the draw is skipped at zero chance, so the
    // random stream stays as before.
    let uniform_frames =
        settings.uniform_frames_chance > 0.0 && random.chance(settings.uniform_frames_chance) && allow_uniform;
    let style = PlacementStyle {
        sparse_chance,
        alignment,
        fan_orientation,
        fan_row_side,
        flow_kinds,
        uniform_frames,
        quick: quick_style.cloned(),
    };
    let order_noise = random.next_fraction() * settings.order_noise;
    let node_count = graph.nodes.len();
    let mut row = vec![0; node_count];
    let mut column = vec![0; node_count];
    // First pass — random order in a column, second — neighbour barycentres with noise. The quick placement starts
    // from the order of the spec and sweeps the barycentres with no noise.
    let passes = quick.map_or(2, |quick| 1 + quick.order_sweeps);
    for pass in 0..passes {
        let use_random_order = quick.is_none() && (pass == 0 || random.chance(settings.keep_random_order_chance));
        let previous_row = row.clone();
        let noisy = quick_style.is_none_or(|style| style.noisy);
        let order_noise = if noisy { order_noise } else { 0.0 };
        let mut order_key = |item: FlowItem, random: &mut Random| -> f64 {
            if !spine.is_empty() && item_nodes(graph, item).iter().any(|node| spine.contains(node)) {
                return f64::MIN;
            }
            let base = if quick.is_some() && pass == 0 {
                item_nodes(graph, item).iter().copied().min().unwrap_or(0) as f64
            } else if use_random_order {
                random.next_fraction()
            } else {
                barycenter_key(graph, item, &previous_row, random, order_noise, &|edge| edge_weight(graph, quick, edge))
            };
            base + sink_bias(graph, item) * settings.sink_bias
        };
        // The rows of the neighbours place the items in the last sweep alone: sweeps that each pushed an item down to
        // its neighbours' rows would push the whole picture down sweep by sweep.
        let rows = (quick.is_some() && pass > 0 && pass + 1 == passes).then_some(previous_row.as_slice());
        let root = build_group(
            graph,
            &root_items(graph),
            &layer,
            &mut order_key,
            &mut random,
            &style,
            rows,
        );
        for (node, slot_row, slot_column) in root.slots {
            row[node] = slot_row;
            column[node] = slot_column;
        }
    }
    // A fan with a flow item among its targets is no block: as one its targets would stand side by side across the
    // flow order, so it starts split. A fan touching the main path starts split unless the placement already made it a
    // proper block: targets side by side, the shared node opposite.
    let in_flow = |fan: usize| original.fans[fan].members.iter().any(|member| flow_nodes.contains(member));
    let split_fans: Vec<usize> = (0..original.fans.len())
        .filter(|&fan| {
            original.fans[fan].blockable
                && (in_flow(fan) || (on_spine(&original.fans[fan]) && !block_slots_valid(original, &row, &column, fan)))
        })
        .collect();
    let genes = Genes {
        // The search joins a split fan as a block beside its shared node or in place.
        split_fans,
        flow_kinds: style.flow_kinds,
        operation: format!("init {seed}"),
        origin: seed,
        ..Genes::new(row, column)
    };

    // A flow the chain did not cover (items at different nesting levels) is repaired by moving.
    if original.flows.is_empty() || placement_is_valid(original, &genes) {
        return (genes, uniform_frames);
    }
    let mut repaired = crate::flows::repair(original, &Laying::from(genes.clone()), placement_is_valid).map_or(genes, Laying::into_genes);
    repaired.operation = format!("init {seed}");
    (repaired, uniform_frames)
}

/// (incoming − outgoing) / all relations of the node: +1 — only incoming, −1 — only outgoing. For a container — the mean.
fn sink_bias(graph: &DiagramGraph, item: FlowItem) -> f64 {
    let nodes = item_nodes(graph, item);
    let mut sum = 0.0;
    for &node in &nodes {
        let incoming = graph.incoming_edges[node].len() as f64;
        let outgoing = graph.outgoing_edges[node].len() as f64;
        if incoming + outgoing > 0.0 {
            sum += (incoming - outgoing) / (incoming + outgoing);
        }
    }
    sum / nodes.len() as f64
}

/// The pull of a relation on the rows of its ends: 1 for the random placement; in the quick placement a band and a
/// main relation pull harder, so the order of a column crosses them last.
fn edge_weight(graph: &DiagramGraph, quick: Option<&QuickSettings>, edge: usize) -> f64 {
    let Some(quick) = quick else { return 1.0 };
    let band = if graph.band(edge).is_some() { quick.band_weight } else { 1.0 };
    let main = if graph.edges[edge].primary && graph.has_primary_edges { quick.main_weight } else { 1.0 };
    band * main
}

/// Column order key: mean row of the item's outside neighbours from the previous pass, plus noise.
fn barycenter_key(
    graph: &DiagramGraph,
    item: FlowItem,
    previous_row: &[i32],
    random: &mut Random,
    noise: f64,
    weight: &dyn Fn(usize) -> f64,
) -> f64 {
    let nodes = item_nodes(graph, item);
    let inside: HashSet<usize> = nodes.iter().copied().collect();
    let mut sum = 0.0;
    let mut count = 0.0;
    for &node in &nodes {
        for &index in graph.outgoing_edges[node]
            .iter()
            .chain(&graph.incoming_edges[node])
        {
            let edge = &graph.edges[index];
            let neighbour = if edge.source == node {
                edge.target
            } else {
                edge.source
            };
            if inside.contains(&neighbour) {
                continue;
            }
            sum += weight(index) * previous_row[neighbour] as f64;
            count += weight(index);
        }
    }
    let own = nodes
        .iter()
        .map(|&node| previous_row[node] as f64)
        .sum::<f64>()
        / nodes.len() as f64;
    (if count > 0.0 { sum / count } else { own }) + (random.next_fraction() - 0.5) * noise
}

fn root_items(graph: &DiagramGraph) -> Vec<FlowItem> {
    let mut items: Vec<FlowItem> = (0..graph.nodes.len())
        .filter(|&node| graph.nodes[node].container.is_none())
        .map(FlowItem::Node)
        .collect();
    items.extend(
        (0..graph.containers.len())
            .filter(|&container| graph.containers[container].parent.is_none())
            .map(FlowItem::Container),
    );
    items
}

fn container_items(graph: &DiagramGraph, container: usize) -> Vec<FlowItem> {
    let mut items: Vec<FlowItem> = graph.containers[container]
        .direct_nodes
        .iter()
        .map(|&node| FlowItem::Node(node))
        .collect();
    items.extend(
        graph.containers[container]
            .children
            .iter()
            .map(|&child| FlowItem::Container(child)),
    );
    items
}

/// Lays out a group of items as a block: columns by layer, a stack inside each column.
fn build_group(
    graph: &DiagramGraph,
    items: &[FlowItem],
    layer: &[i32],
    order_key: &mut dyn FnMut(FlowItem, &mut Random) -> f64,
    random: &mut Random,
    style: &PlacementStyle,
    previous_row: Option<&[i32]>,
) -> Unit {
    let mut units = Vec::new();
    for &item in items {
        match item {
            FlowItem::Node(node) => units.push(Unit {
                width: 1,
                height: 1,
                slots: vec![(node, 0, 0)],
                layer: layer[node] as f64,
                order_key: order_key(item, random),
                nodes: vec![node],
                glued: false,
                single_node: Some(node),
                container: None,
            }),
            FlowItem::Container(container) => {
                let mut block = build_group(
                    graph,
                    &container_items(graph, container),
                    layer,
                    order_key,
                    random,
                    style,
                    previous_row,
                );
                if style.quick.as_ref().is_some_and(|quick| quick.variant.transpose_frames)
                    && graph.containers[container].children.is_empty()
                {
                    block = Unit {
                        width: block.height,
                        height: block.width,
                        slots: block.slots.iter().map(|&(node, row, column)| (node, column, row)).collect(),
                        ..block
                    };
                }
                let all_nodes = &graph.containers[container].all_nodes;
                let mean_layer = all_nodes
                    .iter()
                    .map(|&node| layer[node] as f64)
                    .sum::<f64>()
                    / all_nodes.len() as f64;
                units.push(Unit {
                    layer: mean_layer,
                    order_key: order_key(item, random),
                    nodes: all_nodes.clone(),
                    glued: false,
                    single_node: None,
                    container: Some(container),
                    ..block
                });
            }
        }
    }
    // The cells of the grid: a matrix of their blocks, in the order of the rows and of the columns.
    let area_of = |unit: &Unit| unit.container.and_then(|container| graph.containers[container].area);
    if !units.is_empty() && units.iter().all(|unit| area_of(unit).is_some()) {
        let areas: Vec<GridArea> = units.iter().map(|unit| area_of(unit).expect("an area")).collect();
        return compose_grid(&units, &areas);
    }
    if style.uniform_frames {
        uniform_sibling_frames(graph, &mut units, random);
    }
    let units = if graph.rigid_groups.is_empty() { units } else { merge_rigid_units(graph, units) };
    let merged = merge_flow_units(graph, merge_fan_units(graph, units, style), style, random);
    // Columns are distinct layers in ascending order, with a half-layer step.
    let column_key = |unit: &Unit| (unit.layer * 2.0).round() as i64;
    let mut column_keys: Vec<i64> = merged.iter().map(column_key).collect();
    column_keys.sort_unstable();
    column_keys.dedup();
    let mut stacks: Vec<Vec<Unit>> = vec![Vec::new(); column_keys.len()];
    for unit in merged {
        let index = column_keys
            .binary_search(&column_key(&unit))
            .expect("column key exists");
        stacks[index].push(unit);
    }
    for stack in &mut stacks {
        stack.sort_by(|first, second| first.order_key.total_cmp(&second.order_key));
    }
    if let Some(quick) = &style.quick {
        return quick_stacks(graph, stacks, quick, layer, previous_row);
    }
    // Stacks left to right, sometimes with an empty column between them; sometimes an empty row inside a stack.
    // A fan as a row sticks right below or above its shared node.
    struct PlacedStack {
        parts: Vec<(Unit, i32)>,
        x: i32,
        width: i32,
        height: i32,
    }
    let mut placed = Vec::new();
    let mut x = 0;
    for stack in stacks {
        let mut y = 0;
        let width = stack.iter().map(|unit| unit.width).max().unwrap_or(1);
        let mut parts = Vec::new();
        for index in 0..stack.len() {
            let tight = stack[index].glued || stack.get(index + 1).is_some_and(|next| next.glued);
            let height = stack[index].height;
            parts.push((stack[index].clone(), y));
            y += height
                + if !tight && random.chance(style.sparse_chance) {
                    1
                } else {
                    0
                };
        }
        placed.push(PlacedStack {
            parts,
            x,
            width,
            height: y,
        });
        x += width
            + if random.chance(style.sparse_chance) {
                1
            } else {
                0
            };
    }
    let tallest = placed
        .iter()
        .map(|stack| stack.height)
        .max()
        .unwrap_or(1)
        .max(1);
    let mut slots = Vec::new();
    let mut height = 0;
    for stack in &placed {
        let dy = match style.alignment {
            ColumnAlignment::Top => 0,
            ColumnAlignment::Center => (tallest - stack.height) / 2,
            ColumnAlignment::Jitter => {
                random.below((tallest - stack.height + 1).max(1) as usize) as i32
            }
        };
        for (unit, y) in &stack.parts {
            let dx = (stack.width - unit.width) / 2;
            for &(node, slot_row, slot_column) in &unit.slots {
                slots.push((node, slot_row + y + dy, slot_column + stack.x + dx));
            }
            height = height.max(y + dy + unit.height);
        }
    }
    Unit {
        width: x.max(1),
        height: height.max(1),
        slots,
        layer: 0.0,
        order_key: 0.0,
        nodes: Vec::new(),
        glued: false,
        single_node: None,
        container: None,
    }
}

/// The stacks of a group in the quick placement. Each unit stands at the row its outside neighbours stood at in the
/// previous sweep, where that row is still free in its stack: lines between neighbours run straight. A group wider
/// than its share of the picture is folded into bands of whole stacks, one under another; with `quick.snake` every
/// other band runs right to left, so the end of a band stands over the start of the next.
fn quick_stacks(
    graph: &DiagramGraph,
    stacks: Vec<Vec<Unit>>,
    style: &QuickStyle,
    layer: &[i32],
    previous_row: Option<&[i32]>,
) -> Unit {
    let quick = &style.settings;
    let origin = previous_row.map_or(0, |rows| {
        stacks.iter().flatten().flat_map(|unit| unit.slots.iter().map(|&(node, _, _)| rows[node])).min().unwrap_or(0)
    });
    // The row of the unit's top its outside neighbours ask for, in the group's own rows. A unit with one outside
    // neighbour in an earlier layer — a link of a chain, where its story comes from — weighs that neighbour
    // `quick.chain_weight` times more: a chain keeps its row rather than drift down to what hangs after it. A unit
    // several lines meet at weighs them all alike.
    let wanted = |unit: &Unit| -> Option<f64> {
        let rows = previous_row?;
        let inside: HashSet<usize> = unit.slots.iter().map(|&(node, _, _)| node).collect();
        let neighbour_of = |node: usize, index: usize| {
            let edge = &graph.edges[index];
            if edge.source == node { edge.target } else { edge.source }
        };
        let earlier: HashSet<usize> = unit
            .slots
            .iter()
            .flat_map(|&(node, _, _)| {
                graph.outgoing_edges[node].iter().chain(&graph.incoming_edges[node]).map(move |&index| (node, index))
            })
            .map(|(node, index)| (node, neighbour_of(node, index)))
            .filter(|&(node, neighbour)| !inside.contains(&neighbour) && layer[neighbour] < layer[node])
            .map(|(_, neighbour)| neighbour)
            .collect();
        let chain = earlier.len() == 1;
        let (mut sum, mut count) = (0.0, 0.0);
        for &(node, row, _) in &unit.slots {
            for &index in graph.outgoing_edges[node].iter().chain(&graph.incoming_edges[node]) {
                let neighbour = neighbour_of(node, index);
                if !inside.contains(&neighbour) {
                    let earlier = if chain && layer[neighbour] < layer[node] { quick.chain_weight } else { 1.0 };
                    let weight = edge_weight(graph, Some(quick), index) * earlier;
                    sum += weight * f64::from(rows[neighbour] - origin - row);
                    count += weight;
                }
            }
        }
        (count > 0.0).then(|| sum / count)
    };
    struct Stack {
        parts: Vec<(Unit, i32)>,
        width: i32,
        height: i32,
    }
    let mut placed: Vec<Stack> = Vec::new();
    for stack in stacks {
        let width = stack.iter().map(|unit| unit.width).max().unwrap_or(1);
        let mut parts = Vec::new();
        let mut free = 0;
        for unit in stack {
            let top = wanted(&unit).map_or(free, |row| (row.round() as i32).max(free));
            free = top + unit.height;
            parts.push((unit, top));
        }
        placed.push(Stack { parts, width, height: free });
    }
    // Rows no stack starts at are dropped from the top.
    let first = placed.iter().filter_map(|stack| stack.parts.first().map(|part| part.1)).min().unwrap_or(0);
    for stack in &mut placed {
        for part in &mut stack.parts {
            part.1 -= first;
        }
        stack.height -= first;
    }
    let area: i32 = placed.iter().flat_map(|stack| stack.parts.iter().map(|(unit, _)| unit.width * unit.height)).sum();
    let target = quick_width(quick, f64::from(area));
    let widths: Vec<i32> = placed.iter().map(|stack| stack.width).collect();
    let total: i32 = widths.iter().sum();
    let needed = ((total + target - 1) / target).max(1) as usize;
    let bands = if style.variant.max_bands == 0 {
        filled_bands(&widths, target)
    } else {
        balanced_bands(&widths, needed.min(style.variant.max_bands))
    };
    let full_width =
        bands.iter().map(|band| band.iter().map(|&index| placed[index].width).sum::<i32>()).max().unwrap_or(1);
    let mut slots = Vec::new();
    let mut band_top = 0;
    for (number, band) in bands.iter().enumerate() {
        let reverse = quick.snake && number % 2 == 1;
        let mut x = 0;
        for &index in band {
            let stack = &placed[index];
            let left = if reverse { full_width - x - stack.width } else { x };
            for (unit, top) in &stack.parts {
                let dx = (stack.width - unit.width) / 2;
                slots.extend(unit.slots.iter().map(|&(node, row, column)| (node, row + top + band_top, column + left + dx)));
            }
            x += stack.width;
        }
        band_top += band.iter().map(|&index| placed[index].height).max().unwrap_or(1);
    }
    Unit {
        width: full_width.max(1),
        height: band_top.max(1),
        slots,
        layer: 0.0,
        order_key: 0.0,
        nodes: Vec::new(),
        glued: false,
        single_node: None,
        container: None,
    }
}

/// Consecutive stacks of these widths in bands, each filled up to the target width; a stack wider than it stands alone.
fn filled_bands(widths: &[i32], target: i32) -> Vec<Vec<usize>> {
    let mut bands: Vec<Vec<usize>> = Vec::new();
    let mut band_width = 0;
    for (index, &width) in widths.iter().enumerate() {
        match bands.last_mut() {
            Some(band) if band_width + width <= target => band.push(index),
            _ => {
                bands.push(vec![index]);
                band_width = 0;
            }
        }
        band_width += width;
    }
    bands
}

/// Consecutive stacks of these widths split into this many bands, the widest band as narrow as it can be.
fn balanced_bands(widths: &[i32], count: usize) -> Vec<Vec<usize>> {
    let count = count.clamp(1, widths.len().max(1));
    // best[k][i] — the narrowest widest band of the first i stacks in k bands, cut[k][i] — where its last band starts.
    let size = widths.len();
    let mut prefix = vec![0; size + 1];
    for index in 0..size {
        prefix[index + 1] = prefix[index] + widths[index];
    }
    let mut best = vec![vec![i32::MAX; size + 1]; count + 1];
    let mut cut = vec![vec![0; size + 1]; count + 1];
    best[0][0] = 0;
    for bands in 1..=count {
        for end in 1..=size {
            for start in bands - 1..end {
                if best[bands - 1][start] == i32::MAX {
                    continue;
                }
                let widest = best[bands - 1][start].max(prefix[end] - prefix[start]);
                if widest < best[bands][end] {
                    best[bands][end] = widest;
                    cut[bands][end] = start;
                }
            }
        }
    }
    let mut bands = Vec::new();
    let mut end = size;
    for band in (1..=count).rev() {
        let start = cut[band][end];
        bands.push((start..end).collect());
        end = start;
    }
    bands.reverse();
    bands
}

/// Frames of one group get one shape. The shape is a random one of the smallest that hold the largest frame: for six
/// nodes 2x3, 3x2 and, less often, 1x6 and 6x1. The nodes of each frame are laid into the shape in their flow order,
/// by columns or by rows. A frame with nested frames, and a frame whose fan block would fall apart either way,
/// stays as built.
fn uniform_sibling_frames(graph: &DiagramGraph, units: &mut [Unit], random: &mut Random) {
    // A cell of the grid keeps the shape of its own block: its band gives it its size.
    let frames: Vec<usize> = (0..units.len())
        .filter(|&index| units[index].container.is_some_and(|container| graph.containers[container].area.is_none()))
        .collect();
    let largest = frames
        .iter()
        .map(|&index| units[index].slots.len() as i32)
        .max()
        .unwrap_or(0);
    if frames.len() < 2 || largest < 2 {
        return;
    }
    // Shapes with no spare line; a single line of more than three nodes is three times rarer.
    let mut shapes = Vec::new();
    for width in 1..=largest {
        let height = (largest + width - 1) / width;
        if (width - 1) * height >= largest {
            continue;
        }
        let line = (width == 1 || height == 1) && largest > 3;
        for _ in 0..if line { 1 } else { 3 } {
            shapes.push((width, height));
        }
    }
    let (width, height) = *random.pick(&shapes);
    for &index in &frames {
        let unit = &mut units[index];
        let container = unit.container.expect("frame unit");
        let count = unit.slots.len();
        let by_columns = random.chance(0.5);
        if count < 2 || !graph.containers[container].children.is_empty() {
            continue;
        }
        // A frame with a rigid group keeps its slots.
        if unit.slots.iter().any(|&(node, _, _)| graph.rigid_of_node[node].is_some()) {
            continue;
        }
        let mut order = unit.slots.clone();
        order.sort_by_key(|&(_, row, column)| (column, row));
        let old: HashMap<usize, (i32, i32)> =
            unit.slots.iter().map(|&(node, row, column)| (node, (row, column))).collect();
        for by_columns in [by_columns, !by_columns] {
            let (lines, depth) = if by_columns { (width, height) } else { (height, width) };
            let mut places: Vec<(i32, i32)> = Vec::with_capacity(count);
            if count as i32 <= lines {
                for position in 0..count as i32 {
                    places.push((position * (lines - 1) / (count as i32 - 1), 0));
                }
            } else {
                let (base, rest) = (count as i32 / lines, count as i32 % lines);
                for line in 0..lines {
                    for step in 0..base + i32::from(line < rest) {
                        places.push((line, step));
                    }
                }
            }
            // The outline reaches the far edge: the last node moves there if no line is full.
            if places.iter().all(|&(_, step)| step < depth - 1) {
                places[count - 1].1 = depth - 1;
            }
            let slots: Vec<(usize, i32, i32)> = order
                .iter()
                .zip(&places)
                .map(|(&(node, _, _), &(line, step))| {
                    if by_columns {
                        (node, step, line)
                    } else {
                        (node, line, step)
                    }
                })
                .collect();
            let new: HashMap<usize, (i32, i32)> =
                slots.iter().map(|&(node, row, column)| (node, (row, column))).collect();
            let block_holds = |slots: &HashMap<usize, (i32, i32)>, members: &[usize]| -> bool {
                let at = |member: usize| slots[&member];
                let same_column = members.iter().all(|&member| at(member).1 == at(members[0]).1);
                let same_row = members.iter().all(|&member| at(member).0 == at(members[0]).0);
                if !same_column && !same_row {
                    return false;
                }
                let along = |member: usize| if same_column { at(member).0 } else { at(member).1 };
                let step = along(members[1]) - along(members[0]);
                (step == 1 || step == -1)
                    && members.windows(2).all(|pair| along(pair[1]) - along(pair[0]) == step)
            };
            let fans_hold = graph.fans.iter().all(|fan| {
                fan.members.len() < 2
                    || !fan.members.iter().all(|member| old.contains_key(member))
                    || !block_holds(&old, &fan.members)
                    || block_holds(&new, &fan.members)
            });
            if fans_hold {
                unit.slots = slots;
                unit.width = width;
                unit.height = height;
                break;
            }
        }
    }
}

/// Rigid groups of this group of items become ready blocks: every node in its relative slot. The block of a tall
/// node outside the strict flows — the node over its covered slots — stays the block of that node: a flow chain
/// takes it as its item.
fn merge_rigid_units(graph: &DiagramGraph, mut units: Vec<Unit>) -> Vec<Unit> {
    for (index, group) in graph.rigid_groups.iter().enumerate() {
        let positions: Vec<Option<usize>> = group
            .nodes
            .iter()
            .map(|&node| units.iter().position(|unit| unit.single_node == Some(node)))
            .collect();
        if positions.iter().any(Option::is_none) {
            continue;
        }
        let positions: Vec<usize> = positions.into_iter().flatten().collect();
        let count = positions.len() as f64;
        let block = Unit {
            width: group.width,
            height: group.height,
            slots: group.nodes.iter().zip(&group.slots).map(|(&node, &(row, column))| (node, row, column)).collect(),
            layer: positions.iter().map(|&position| units[position].layer).sum::<f64>() / count,
            order_key: positions.iter().map(|&position| units[position].order_key).sum::<f64>() / count,
            nodes: group.nodes.clone(),
            glued: false,
            single_node: (index >= graph.strict_groups).then_some(group.nodes[0]),
            container: None,
        };
        let mut sorted = positions;
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        for position in sorted {
            units.remove(position);
        }
        units.push(block);
    }
    units
}

/// Flow chains in this group become blocks: consecutive flow items that are all blocks
/// of this group are placed in order, each next one randomly within the allowed band after the previous one.
/// Items at other nesting levels are placed by the regular layout; the order between them is fixed by repair.
fn merge_flow_units(
    graph: &DiagramGraph,
    mut units: Vec<Unit>,
    style: &PlacementStyle,
    random: &mut Random,
) -> Vec<Unit> {
    for (index, flow) in graph.flows.iter().enumerate() {
        // A strict flow already stands as a rigid block.
        if flow.kind.is_strict() {
            continue;
        }
        let unit_of = |units: &[Unit], item: FlowItem| {
            units.iter().position(|unit| match item {
                FlowItem::Node(node) => unit.single_node == Some(node),
                FlowItem::Container(container) => unit.container == Some(container),
            })
        };
        let mut start = 0;
        while start < flow.items.len() {
            let mut end = start;
            while end < flow.items.len() && unit_of(&units, flow.items[end]).is_some() {
                end += 1;
            }
            if end - start >= 2 {
                let positions: Vec<usize> = flow.items[start..end]
                    .iter()
                    .map(|&item| unit_of(&units, item).expect("block exists"))
                    .collect();
                let chain: Vec<Unit> = positions
                    .iter()
                    .map(|&position| units[position].clone())
                    .collect();
                let composed = compose_chain(
                    &chain,
                    style.flow_kinds[index],
                    style.sparse_chance,
                    style.quick.is_some(),
                    random,
                );
                let mut sorted = positions.clone();
                sorted.sort_unstable_by(|a, b| b.cmp(a));
                for position in sorted {
                    units.remove(position);
                }
                units.push(composed);
            }
            start = end.max(start + 1);
        }
    }
    units
}

/// A chain of flow blocks as one block. Left to right — the next one is to the right, in a row next to the previous;
/// top to bottom — below, in a column next to it; sector — right or below, never left or above.
fn compose_chain(chain: &[Unit], kind: FlowKind, sparse_chance: f64, quick: bool, random: &mut Random) -> Unit {
    // The quick placement stands the chain on one line: no jitter, a sector runs to the right.
    let kind = if quick && kind == FlowKind::LeftToRightTopToBottom { FlowKind::LeftToRight } else { kind };
    let jitter = |random: &mut Random| -> i32 {
        if quick || random.chance(0.7) {
            0
        } else if random.chance(0.5) {
            1
        } else {
            -1
        }
    };
    let mut placed: Vec<(i32, i32)> = Vec::new();
    for index in 0..chain.len() {
        let gap = if random.chance(sparse_chance) { 1 } else { 0 };
        let (x, y) = if index == 0 {
            (0, 0)
        } else {
            let (px, py) = placed[index - 1];
            let previous = &chain[index - 1];
            match kind {
                FlowKind::LeftToRight => (px + previous.width + gap, py + jitter(random)),
                FlowKind::TopToBottom => (px + jitter(random), py + previous.height + gap),
                _ => {
                    let step = if random.chance(0.3) { 1 } else { 0 };
                    if random.chance(0.5) {
                        (px + previous.width + gap, py + step)
                    } else {
                        (px + step, py + previous.height + gap)
                    }
                }
            }
        };
        placed.push((x, y));
    }
    let min_x = placed.iter().map(|p| p.0).min().unwrap_or(0);
    let min_y = placed.iter().map(|p| p.1).min().unwrap_or(0);
    let mut slots = Vec::new();
    let (mut width, mut height) = (1, 1);
    for (unit, &(x, y)) in chain.iter().zip(&placed) {
        let (x, y) = (x - min_x, y - min_y);
        for &(node, slot_row, slot_column) in &unit.slots {
            slots.push((node, slot_row + y, slot_column + x));
        }
        width = width.max(x + unit.width);
        height = height.max(y + unit.height);
    }
    let count = chain.len() as f64;
    Unit {
        width,
        height,
        slots,
        layer: chain.iter().map(|unit| unit.layer).sum::<f64>() / count,
        order_key: chain.iter().map(|unit| unit.order_key).sum::<f64>() / count,
        nodes: chain.iter().flat_map(|unit| unit.nodes.clone()).collect(),
        glued: false,
        single_node: None,
        container: None,
    }
}

/// The areas of the grid as one block: every area a block built as a container is, the column bands side by side,
/// each as wide as its widest area of one column, the row bands one under another, each as tall as its tallest area
/// of one row; an area over several bands that does not fit them grows its last band. Every area at the top left of
/// its place, no jitter. A grid of rows alone has one column band, of columns alone one row band.
fn compose_grid(units: &[Unit], areas: &[GridArea]) -> Unit {
    // The bands that hold an area, in spec order, and the offset of each: the sum of the sizes before it.
    let offsets = |span_of: &dyn Fn(&GridArea) -> Option<BandSpan>, size: &dyn Fn(&Unit) -> i32| {
        let mut sizes: BTreeMap<Option<usize>, i32> = BTreeMap::new();
        let (single, spanning): (Vec<_>, Vec<_>) =
            units.iter().zip(areas).partition(|(_, area)| span_of(area).is_none_or(|span| span.first == span.last));
        for (unit, area) in single {
            let size = size(unit);
            sizes.entry(span_of(area).map(|span| span.first)).and_modify(|largest| *largest = (*largest).max(size)).or_insert(size);
        }
        // A band only spanning areas cover keeps one slot; a spanning area that does not fit grows its last band.
        for (unit, area) in spanning {
            let span = span_of(area).expect("a span");
            let room: i32 = (span.first..=span.last).map(|band| *sizes.entry(Some(band)).or_insert(1)).sum();
            *sizes.entry(Some(span.last)).or_insert(0) += (size(unit) - room).max(0);
        }
        let mut offset = 0;
        let mut at = BTreeMap::new();
        for (band, size) in sizes {
            at.insert(band, offset);
            offset += size;
        }
        (at, offset)
    };
    let (row_at, height) = offsets(&|area| area.row, &|unit| unit.height);
    let (column_at, width) = offsets(&|area| area.column, &|unit| unit.width);
    let mut slots = Vec::new();
    for (unit, area) in units.iter().zip(areas) {
        let (y, x) = (row_at[&area.row.map(|span| span.first)], column_at[&area.column.map(|span| span.first)]);
        slots.extend(unit.slots.iter().map(|&(node, row, column)| (node, row + y, column + x)));
    }
    Unit {
        width,
        height,
        slots,
        layer: 0.0,
        order_key: 0.0,
        nodes: units.iter().flat_map(|unit| unit.nodes.clone()).collect(),
        glued: false,
        single_node: None,
        container: None,
    }
}

/// Targets of a fan block of this group — one block as a column or row. A row keeps the shared node's key.
fn merge_fan_units(graph: &DiagramGraph, units: Vec<Unit>, style: &PlacementStyle) -> Vec<Unit> {
    let unit_of_node = |node: usize| units.iter().position(|unit| unit.single_node == Some(node));
    let mut used = vec![false; units.len()];
    let mut result = Vec::new();
    for (fan_index, fan) in graph.fans.iter().enumerate() {
        let Some(orientation) = style.fan_orientation[fan_index] else {
            continue;
        };
        let member_units: Vec<Option<usize>> = fan
            .members
            .iter()
            .map(|&member| unit_of_node(member))
            .collect();
        if member_units
            .iter()
            .any(|unit| unit.is_none_or(|index| used[index]))
        {
            continue;
        }
        let member_units: Vec<usize> = member_units.into_iter().flatten().collect();
        for &index in &member_units {
            used[index] = true;
        }
        let as_row = orientation == Axis::Right;
        // Each target brings the slots of its own block: a tall target the slots it covers. In a column the next
        // target starts under the previous one's block; in a row the tops stand on one row.
        let mut slots: Vec<(usize, i32, i32)> = Vec::new();
        let mut nodes = Vec::new();
        let (mut width, mut height) = (0, 0);
        for &index in &member_units {
            let member = &units[index];
            let (row, column) = if as_row { (0, width) } else { (height, 0) };
            slots.extend(member.slots.iter().map(|&(node, slot_row, slot_column)| (node, slot_row + row, slot_column + column)));
            nodes.extend(member.nodes.iter().copied());
            if as_row {
                width += member.width;
                height = height.max(member.height);
            } else {
                height += member.height;
                width = width.max(member.width);
            }
        }
        let mut unit = Unit {
            width,
            height,
            slots,
            layer: units[member_units[0]].layer,
            order_key: member_units
                .iter()
                .map(|&index| units[index].order_key)
                .sum::<f64>()
                / member_units.len() as f64,
            nodes,
            glued: false,
            single_node: None,
            container: None,
        };
        if as_row {
            // Key of the shared node or of the block holding it, plus or minus a small share: the block lands next to it.
            if let Some(owner) = units
                .iter()
                .find(|candidate| candidate.nodes.contains(&fan.common_node))
            {
                unit.order_key = owner.order_key + style.fan_row_side[fan_index] * 1e-6;
                unit.glued = true;
            }
        }
        result.push(unit);
    }
    for (index, unit) in units.into_iter().enumerate() {
        if !used[index] {
            result.push(unit);
        }
    }
    result
}

/// Whether a placement is valid: one slot holds one node, the slots a tall node covers stand under it, fan blocks
/// stand side by side, containers hold no foreign nodes, containers are either nested as a tree or disjoint, the
/// bands of every binding and the flows keep their order.
pub fn placement_is_valid(graph: &DiagramGraph, genes: &Genes) -> bool {
    placement_is_valid_among(graph, genes, &vec![true; graph.nodes.len()])
}

/// Validity of a placement of placed nodes only: other nodes occupy no slots, a container frame
/// encloses its placed nodes, a fan block is checked once all its targets are placed.
pub fn placement_is_valid_among(graph: &DiagramGraph, genes: &Genes, placed: &[bool]) -> bool {
    let (row, column) = (&genes.row, &genes.column);
    let mut occupied = HashSet::default();
    for node in (0..graph.nodes.len()).filter(|&node| placed[node]) {
        if row[node] < 0 || column[node] < 0 || !occupied.insert((row[node], column[node])) {
            return false;
        }
    }
    if !graph.covered_hold(genes, placed) {
        return false;
    }
    for fan in 0..graph.fans.len() {
        if is_block(graph, genes, fan)
            && graph.fans[fan].members.iter().all(|&member| placed[member])
            && !block_slots_valid(graph, row, column, fan)
        {
            return false;
        }
    }
    // The bound container rectangles: a stretched frame also accepts no foreign nodes.
    let rects = crate::flows::bound_rects(graph, genes, placed);
    for (container_index, container) in graph.containers.iter().enumerate() {
        let Some(rect) = rects[container_index] else {
            continue;
        };
        let members: HashSet<usize> = container.all_nodes.iter().copied().collect();
        for node in (0..graph.nodes.len()).filter(|&node| placed[node]) {
            if members.contains(&node) {
                continue;
            }
            if row[node] >= rect.first_row
                && row[node] <= rect.last_row
                && column[node] >= rect.first_column
                && column[node] <= rect.last_column
            {
                return false;
            }
        }
    }
    for first in 0..graph.containers.len() {
        for second in first + 1..graph.containers.len() {
            if graph.container_contains(first, second) || graph.container_contains(second, first) {
                continue;
            }
            let (Some(a), Some(b)) = (rects[first], rects[second]) else {
                continue;
            };
            if a.first_row <= b.last_row
                && b.first_row <= a.last_row
                && a.first_column <= b.last_column
                && b.first_column <= a.last_column
            {
                return false;
            }
        }
    }
    // Every binding keeps its bands in order: the rows and the columns of a grid as the spec lists them.
    if crate::flows::bindings(graph).any(|binding| crate::flows::first_violation(binding, &rects).is_some()) {
        return false;
    }
    crate::flows::flows_valid_among(graph, genes, &rects, placed)
}

/// Mutation child: a valid one as is; one that broke flow order — after repair. The second value tells
/// whether repair happened: it moves many nodes, so all child routes are routed anew.
pub fn accept(graph: &DiagramGraph, child: Laying) -> Option<(Laying, bool)> {
    use crate::stats;
    if placement_is_valid(graph, &child) {
        stats::add(&stats::BUILT_VALID, 1);
        return Some((child, false));
    }
    let repaired = crate::flows::repair(graph, &child, placement_is_valid);
    stats::add(if repaired.is_some() { &stats::BUILT_REPAIRED } else { &stats::BUILT_INVALID }, 1);
    repaired.map(|repaired| (repaired, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    #[test]
    fn initial_placement_is_valid_for_many_seeds() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}],
               "containers":[{"id":"box","contains":["b","c"]}],"fans":[{"id":"f"}],
               "relations":[{"from":"a","to":"b","role":"main"},{"from":"b","to":"c","role":"main"},
                            {"from":"c","to":"d","fan":"f"},{"from":"c","to":"e","fan":"f"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let settings = Settings::for_tests();
        for seed in 0..200 {
            let genes = initial_placement(&graph, seed, &settings.placement);
            assert!(
                placement_is_valid(&graph, &genes),
                "seed {seed}: {:?} {:?}",
                genes.row,
                genes.column
            );
        }
    }

    /// Tall nodes: free, in a frame, in a strict column, as a target of a fan. Every placement keeps the slots a
    /// node covers under it, and no node stands in them.
    #[test]
    fn initial_placement_keeps_covered_slots() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},
                         {"id":"e","name":"E"},{"id":"f","name":"F"},{"id":"g","name":"G"}],
               "containers":[{"id":"box","contains":["b","c"]},{"id":"other","contains":["f","g"]}],
               "fans":[{"id":"fan"}],
               "flows":[{"id":"list","kind":"column","items":["d","e"]}],
               "relations":[{"from":"a","to":"b"},{"from":"b","to":"c"},{"from":"c","to":"d"},
                            {"from":"a","to":"f","fan":"fan"},{"from":"a","to":"g","fan":"fan"}]}"#,
        );
        // a 3 slots, b 2, d 2, f 2.
        let graph = DiagramGraph::with_spans(&spec, &[3, 2, 1, 2, 1, 2, 1]).unwrap();
        assert_eq!((graph.real_nodes, graph.nodes.len(), graph.strict_groups), (7, 12, 1));
        assert_eq!(graph.covered_slots(0), 7..9);
        assert_eq!((graph.span_of(0), graph.span_of(2), graph.span_of(8), graph.owner_of(8)), (3, 1, 1, 0));
        // The strict column steps past the slots of its tall item; a fan with a tall target is not a block.
        let list = &graph.rigid_groups[0];
        assert_eq!((&list.nodes, &list.slots, list.height), (&vec![3, 4, 10], &vec![(0, 0), (2, 0), (1, 0)], 3));
        assert!(!graph.fans[0].blockable);
        assert_eq!(graph.rigid_groups.len(), 4);
        let settings = Settings::for_tests();
        for seed in 0..200 {
            let genes = initial_placement(&graph, seed, &settings.placement);
            assert!(placement_is_valid(&graph, &genes), "seed {seed}: {:?} {:?}", genes.row, genes.column);
            assert!(crate::flows::rigid_groups_hold(&graph, &genes), "seed {seed}");
            // A layout file keeps the slots of the nodes; the covered ones come back on reading.
            let mut read = graph.stored_genes(&genes);
            assert_eq!(read.row.len(), 7);
            graph.restore_covered(&mut read);
            assert_eq!((&read.row, &read.column), (&genes.row, &genes.column));
            // A node put into a covered slot is not a valid placement.
            let mut broken = genes.clone();
            (broken.row[2], broken.column[2]) = (genes.row[0] + 1, genes.column[0]);
            assert!(!placement_is_valid(&graph, &broken));
        }
    }
}
