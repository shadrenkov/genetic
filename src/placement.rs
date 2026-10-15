//! Initial placement of nodes on cells: structural, highly random, deliberately sparse.
//! A container is a block of cells; its members and nested blocks are laid out the same way inside.
//! Columns follow flow layers; column order, empty cells and fan block orientation are random.
//! A share of placements is compact: the columns of layers are folded one under the other.
//! The placement validity check lives here too.

use crate::fans::{BlockOrientation, block_cells_valid, is_block};
use crate::flows::{CONCRETE_KINDS, FlowItem, FlowKind};
use crate::genes::{ALL_ROUTING_ORDERS, Genes};
use crate::graph::{DiagramGraph, FanDirection};
use crate::random::Random;
use crate::settings::PlacementSettings;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Placement layers: sources on the left, targets on the right. Fan block targets share a layer:
/// as a column — the one after the shared node (or before it for an incoming fan), as a row — the shared node's layer.
/// Other nodes are pulled right so that relations between different components go left to right.
fn placement_layers(
    graph: &DiagramGraph,
    fan_orientation: &[Option<BlockOrientation>],
) -> Vec<i32> {
    let node_count = graph.nodes.len();
    let mut layer = graph.flow_layer.clone();
    let mut fixed = vec![false; node_count];
    let flow_edges: Vec<usize> = (0..graph.edges.len())
        .filter(|&edge| graph.edges[edge].primary || !graph.has_primary_edges)
        .collect();
    let mut oriented_fans: Vec<usize> = (0..graph.fans.len())
        .filter(|&fan| fan_orientation[fan].is_some())
        .collect();
    oriented_fans.sort_by_key(|&fan| layer[graph.fans[fan].common_node]);
    let relax = |layer: &mut Vec<i32>, fixed: &[bool]| {
        for _ in 0..node_count {
            let mut changed = false;
            for &edge in &flow_edges {
                let edge = &graph.edges[edge];
                if fixed[edge.target]
                    || graph.component_of_node[edge.source] == graph.component_of_node[edge.target]
                {
                    continue;
                }
                if layer[edge.target] < layer[edge.source] + 1 {
                    layer[edge.target] = layer[edge.source] + 1;
                    changed = true;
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
            (Some(BlockOrientation::Row), _) => base,
            (_, FanDirection::Outgoing) => base + 1,
            (_, FanDirection::Incoming) => base - 1,
        };
        for &member in &graph.fans[fan].members {
            layer[member] = target;
            fixed[member] = true;
        }
    }
    relax(&mut layer, &fixed);
    // A covered cell stands in the layer of its node.
    for node in 0..graph.real_nodes {
        for cell in graph.covered_cells(node) {
            layer[cell] = layer[node];
        }
    }
    let minimum = *layer.iter().min().unwrap_or(&0);
    layer.iter().map(|value| value - minimum).collect()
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
enum Item {
    Node(usize),
    Container(usize),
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
    fan_orientation: Vec<Option<BlockOrientation>>,
    /// Fan as a row: +1 — below the shared node, -1 — above.
    fan_row_side: Vec<f64>,
    /// Kind of each flow in this placement.
    flow_kinds: Vec<FlowKind>,
    /// Frames of one parent get one size: the smaller ones are stretched with empty cells.
    uniform_frames: bool,
    /// Compact placement: the columns of every group are folded to a height of the square root of the group's
    /// cells times this stretch; None — a column per layer.
    compact: Option<f64>,
}

/// Block of items: size in cells and node cells relative to the top-left corner.
#[derive(Clone)]
struct Unit {
    width: i32,
    height: i32,
    cells: Vec<(usize, i32, i32)>,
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

/// Initial placement from a seed: node cells, other genes at defaults.
pub fn initial_placement(graph: &DiagramGraph, seed: u32, settings: &PlacementSettings) -> Genes {
    let (genes, uniform_frames, compact) = build_placement(graph, seed, settings, true, true);
    if !(uniform_frames || compact) || placement_is_valid(graph, &genes) {
        return genes;
    }
    // A reshaped frame may still break the placement: it is then built again with the frames as they are.
    if uniform_frames {
        let (genes, _, compact) = build_placement(graph, seed, settings, false, true);
        if !compact || placement_is_valid(graph, &genes) {
            return genes;
        }
    }
    // So may folded columns: the placement is then built with a column per layer.
    build_placement(graph, seed, settings, false, false).0
}

/// The placement, whether frames of one parent were given one size in it and whether its columns were folded.
fn build_placement(
    graph: &DiagramGraph,
    seed: u32,
    settings: &PlacementSettings,
    allow_uniform: bool,
    allow_compact: bool,
) -> (Genes, bool, bool) {
    let mut random = Random::new(seed);
    // Temporary fans: a random part of the candidates stands as blocks in this placement only. The genes, routing
    // and score know only the spec fans, so a temporary fan gets neither the costs nor the gains of a fan.
    let original = graph;
    let with_temporary_fans;
    let graph = if graph.free_fans.is_empty() || settings.temporary_fan_chance <= 0.0 {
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
    // are aligned to the top and have no empty cells above, so the path stands in one row. A fan block with a target
    // on the path would pull the path apart: such fans start split, the search may join them later.
    // A diagram with flows keeps their order instead: the two would pull blocks in different directions.
    let spine: HashSet<usize> = if settings.main_path_chance > 0.0
        && graph.flows.is_empty()
        && random.chance(settings.main_path_chance)
    {
        main_path(graph).into_iter().collect()
    } else {
        HashSet::new()
    };
    let on_spine = |fan: &crate::graph::Fan| fan.members.iter().any(|member| spine.contains(member));
    let fan_orientation: Vec<Option<BlockOrientation>> = graph
        .fans
        .iter()
        .map(|fan| {
            if !fan.blockable || fan.members.iter().any(|member| flow_nodes.contains(member)) || on_spine(fan) {
                return None;
            }
            let same_container =
                graph.nodes[fan.common_node].container == graph.nodes[fan.members[0]].container;
            if same_container
                && fan.members.len() <= settings.fan_row_max
                && random.chance(settings.fan_row_chance)
            {
                Some(BlockOrientation::Row)
            } else {
                Some(BlockOrientation::Column)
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
    let layer = placement_layers(graph, &fan_orientation);
    // Flow kind: set by the spec; for auto — a random concrete one, the search changes it later.
    let flow_kinds: Vec<FlowKind> = graph
        .flows
        .iter()
        .map(|flow| match flow.kind {
            FlowKind::Auto => *random.pick(&CONCRETE_KINDS),
            kind => kind,
        })
        .collect();
    let sparse_chance = settings.sparse_chance[0]
        + random.next_fraction() * (settings.sparse_chance[1] - settings.sparse_chance[0]);
    let alignment = *random.pick(&[
        ColumnAlignment::Top,
        ColumnAlignment::Center,
        ColumnAlignment::Jitter,
    ]);
    let (sparse_chance, alignment) = if spine.is_empty() {
        (sparse_chance, alignment)
    } else {
        (0.0, ColumnAlignment::Top)
    };
    // Frames of one parent get one size in a share of placements; the draw is skipped at zero chance, so the
    // random stream stays as before.
    let uniform_frames =
        settings.uniform_frames_chance > 0.0 && random.chance(settings.uniform_frames_chance) && allow_uniform;
    // A share of placements is compact: folded columns, no empty cells. The main path in one row needs a column
    // per layer. The draws are skipped at zero chance, so the random stream stays as before.
    let compact = if settings.compact_chance > 0.0 {
        let drawn = random.chance(settings.compact_chance);
        let stretch = settings.compact_stretch[0]
            + random.next_fraction() * (settings.compact_stretch[1] - settings.compact_stretch[0]);
        (drawn && allow_compact && spine.is_empty()).then_some(stretch)
    } else {
        None
    };
    let sparse_chance = if compact.is_some() { 0.0 } else { sparse_chance };
    let style = PlacementStyle {
        sparse_chance,
        alignment,
        fan_orientation,
        fan_row_side,
        flow_kinds,
        uniform_frames,
        compact,
    };
    let order_noise = random.next_fraction() * settings.order_noise;
    let node_count = graph.nodes.len();
    let mut row = vec![0; node_count];
    let mut column = vec![0; node_count];
    // First pass — random order in a column, second — neighbour barycentres with noise.
    for pass in 0..2 {
        let use_random_order = pass == 0 || random.chance(settings.keep_random_order_chance);
        let previous_row = row.clone();
        let mut order_key = |item: Item, random: &mut Random| -> f64 {
            if !spine.is_empty() && item_nodes(graph, item).iter().any(|node| spine.contains(node)) {
                return f64::MIN;
            }
            let base = if use_random_order {
                random.next_fraction()
            } else {
                barycenter_key(graph, item, &previous_row, random, order_noise)
            };
            base + sink_bias(graph, item) * settings.sink_bias
        };
        let root = build_group(
            graph,
            &root_items(graph),
            &layer,
            &mut order_key,
            &mut random,
            &style,
        );
        for (node, cell_row, cell_column) in root.cells {
            row[node] = cell_row + settings.margin_cells;
            column[node] = cell_column + settings.margin_cells;
        }
    }
    // A fan touching the main path starts split unless the placement already made it a proper block: targets side
        // by side, the shared node opposite.
    let split_fans: Vec<usize> = (0..original.fans.len())
            .filter(|&fan| {
                original.fans[fan].blockable
                    && (original.fans[fan]
                        .members
                        .iter()
                        .any(|member| flow_nodes.contains(member))
                        || (on_spine(&original.fans[fan])
                            && !block_cells_valid(original, &row, &column, fan)))
            })
            .collect();
    let genes = Genes {
        row,
        column,
        extra_column_rails: Vec::new(),
        extra_row_rails: Vec::new(),
        routing_order: ALL_ROUTING_ORDERS[(seed as usize) % ALL_ROUTING_ORDERS.len()],
        routing_seed: seed,
        avoided_sides: BTreeMap::new(),
        // A fan whose targets are flow items is routed relation by relation: as a block its targets would stand side by side
        // across the flow order. The search may assemble it again.
        split_fans,
        flow_kinds: style.flow_kinds,
        split_at_source: Vec::new(),
        changed_edges: Vec::new(),
        operation: format!("init {seed}"),
        cause: String::new(),
        picked: String::new(),
        path: String::new(),
        shift: (0, 0),
    };
    // A flow the chain did not cover (items at different nesting levels) is repaired by moving.
    if original.flows.is_empty() || placement_is_valid(original, &genes) {
        return (genes, uniform_frames, compact.is_some());
    }
    let mut repaired = crate::flows::repair(original, &genes, placement_is_valid).unwrap_or(genes);
    repaired.operation = format!("init {seed}");
    (repaired, uniform_frames, compact.is_some())
}

/// Nodes of an item: the node itself or all nodes of the container.
fn item_nodes(graph: &DiagramGraph, item: Item) -> Vec<usize> {
    match item {
        Item::Node(node) => vec![node],
        Item::Container(container) => graph.containers[container].all_nodes.clone(),
    }
}

/// (incoming − outgoing) / all relations of the node: +1 — only incoming, −1 — only outgoing. For a container — the mean.
fn sink_bias(graph: &DiagramGraph, item: Item) -> f64 {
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

/// Column order key: mean row of the item's outside neighbours from the previous pass, plus noise.
fn barycenter_key(
    graph: &DiagramGraph,
    item: Item,
    previous_row: &[i32],
    random: &mut Random,
    noise: f64,
) -> f64 {
    let nodes = item_nodes(graph, item);
    let inside: HashSet<usize> = nodes.iter().copied().collect();
    let mut sum = 0.0;
    let mut count = 0.0;
    for &node in &nodes {
        for &edge in graph.outgoing_edges[node]
            .iter()
            .chain(&graph.incoming_edges[node])
        {
            let edge = &graph.edges[edge];
            let neighbour = if edge.source == node {
                edge.target
            } else {
                edge.source
            };
            if inside.contains(&neighbour) {
                continue;
            }
            sum += previous_row[neighbour] as f64;
            count += 1.0;
        }
    }
    let own = nodes
        .iter()
        .map(|&node| previous_row[node] as f64)
        .sum::<f64>()
        / nodes.len() as f64;
    (if count > 0.0 { sum / count } else { own }) + (random.next_fraction() - 0.5) * noise
}

fn root_items(graph: &DiagramGraph) -> Vec<Item> {
    let mut items: Vec<Item> = (0..graph.nodes.len())
        .filter(|&node| graph.nodes[node].container.is_none())
        .map(Item::Node)
        .collect();
    items.extend(
        (0..graph.containers.len())
            .filter(|&container| graph.containers[container].parent.is_none())
            .map(Item::Container),
    );
    items
}

fn container_items(graph: &DiagramGraph, container: usize) -> Vec<Item> {
    let mut items: Vec<Item> = graph.containers[container]
        .direct_nodes
        .iter()
        .map(|&node| Item::Node(node))
        .collect();
    items.extend(
        graph.containers[container]
            .children
            .iter()
            .map(|&child| Item::Container(child)),
    );
    items
}

/// Lays out a group of items as a block: columns by layer, a stack inside each column.
fn build_group(
    graph: &DiagramGraph,
    items: &[Item],
    layer: &[i32],
    order_key: &mut dyn FnMut(Item, &mut Random) -> f64,
    random: &mut Random,
    style: &PlacementStyle,
) -> Unit {
    let mut units = Vec::new();
    for &item in items {
        match item {
            Item::Node(node) => units.push(Unit {
                width: 1,
                height: 1,
                cells: vec![(node, 0, 0)],
                layer: layer[node] as f64,
                order_key: order_key(item, random),
                nodes: vec![node],
                glued: false,
                single_node: Some(node),
                container: None,
            }),
            Item::Container(container) => {
                let block = build_group(
                    graph,
                    &container_items(graph, container),
                    layer,
                    order_key,
                    random,
                    style,
                );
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
    if let Some(stretch) = style.compact {
        stacks = fold_stacks(stacks, stretch);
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
    let mut cells = Vec::new();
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
            for &(node, cell_row, cell_column) in &unit.cells {
                cells.push((node, cell_row + y + dy, cell_column + stack.x + dx));
            }
            height = height.max(y + dy + unit.height);
        }
    }
    Unit {
        width: x.max(1),
        height: height.max(1),
        cells,
        layer: 0.0,
        order_key: 0.0,
        nodes: Vec::new(),
        glued: false,
        single_node: None,
        container: None,
    }
}

/// Folds the columns of a group: neighbouring columns are joined, the later one under the earlier, while the joined
/// column is not higher than the target — the square root of the group's cells times `stretch`, and not lower than
/// the tallest block. The layers then read top to bottom inside a column and left to right between columns.
fn fold_stacks(stacks: Vec<Vec<Unit>>, stretch: f64) -> Vec<Vec<Unit>> {
    let units = || stacks.iter().flatten();
    let area: i32 = units().map(|unit| unit.width * unit.height).sum();
    let tallest = units().map(|unit| unit.height).max().unwrap_or(1);
    let target = (((area as f64).sqrt() * stretch).ceil() as i32).max(tallest);
    let mut folded: Vec<Vec<Unit>> = Vec::new();
    let mut height = 0;
    for stack in stacks {
        let stack_height: i32 = stack.iter().map(|unit| unit.height).sum();
        match folded.last_mut() {
            Some(last) if height + stack_height <= target => {
                last.extend(stack);
                height += stack_height;
            }
            _ => {
                folded.push(stack);
                height = stack_height;
            }
        }
    }
    folded
}

/// Frames of one group get one shape. The shape is a random one of the smallest that hold the largest frame: for six
/// nodes 2x3, 3x2 and, less often, 1x6 and 6x1. The nodes of each frame are laid into the shape in their flow order,
/// by columns or by rows. A frame with nested frames, and a frame whose fan block would fall apart either way,
/// stays as built.
fn uniform_sibling_frames(graph: &DiagramGraph, units: &mut [Unit], random: &mut Random) {
    let frames: Vec<usize> = (0..units.len())
        .filter(|&index| units[index].container.is_some())
        .collect();
    let largest = frames
        .iter()
        .map(|&index| units[index].cells.len() as i32)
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
        let count = unit.cells.len();
        let by_columns = random.chance(0.5);
        if count < 2 || !graph.containers[container].children.is_empty() {
            continue;
        }
        // A frame with a rigid group keeps its cells.
        if unit.cells.iter().any(|&(node, _, _)| graph.rigid_of_node[node].is_some()) {
            continue;
        }
        let mut order = unit.cells.clone();
        order.sort_by_key(|&(_, row, column)| (column, row));
        let old: HashMap<usize, (i32, i32)> =
            unit.cells.iter().map(|&(node, row, column)| (node, (row, column))).collect();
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
            let cells: Vec<(usize, i32, i32)> = order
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
                cells.iter().map(|&(node, row, column)| (node, (row, column))).collect();
            let block_holds = |cells: &HashMap<usize, (i32, i32)>, members: &[usize]| -> bool {
                let at = |member: usize| cells[&member];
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
                unit.cells = cells;
                unit.width = width;
                unit.height = height;
                break;
            }
        }
    }
}

/// Rigid groups of this group of items become ready blocks: every node in its relative cell. The block of a tall
/// node outside the strict flows — the node over its covered cells — stays the block of that node: a flow chain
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
            cells: group.nodes.iter().zip(&group.cells).map(|(&node, &(row, column))| (node, row, column)).collect(),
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
                    flow.same_size,
                    style.sparse_chance,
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
/// With same_size the chain step is the largest size: stretched frames do not overlap neighbours.
fn compose_chain(
    chain: &[Unit],
    kind: FlowKind,
    same_size: bool,
    sparse_chance: f64,
    random: &mut Random,
) -> Unit {
    let widest = chain.iter().map(|unit| unit.width).max().unwrap_or(1);
    let tallest = chain.iter().map(|unit| unit.height).max().unwrap_or(1);
    let step_width = |unit: &Unit| if same_size { widest } else { unit.width };
    let step_height = |unit: &Unit| if same_size { tallest } else { unit.height };
    let jitter = |random: &mut Random| -> i32 {
        if random.chance(0.7) {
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
                FlowKind::LeftToRight => (
                    px + previous.width + gap,
                    py + if same_size { 0 } else { jitter(random) },
                ),
                FlowKind::TopToBottom => (
                    px + if same_size { 0 } else { jitter(random) },
                    py + previous.height + gap,
                ),
                _ => {
                    let step = if !same_size && random.chance(0.3) {
                        1
                    } else {
                        0
                    };
                    if random.chance(0.5) {
                        (px + step_width(previous) + gap, py + step)
                    } else {
                        (px + step, py + step_height(previous) + gap)
                    }
                }
            }
        };
        placed.push((x, y));
    }
    let min_x = placed.iter().map(|p| p.0).min().unwrap_or(0);
    let min_y = placed.iter().map(|p| p.1).min().unwrap_or(0);
    let mut cells = Vec::new();
    let (mut width, mut height) = (1, 1);
    for (unit, &(x, y)) in chain.iter().zip(&placed) {
        let (x, y) = (x - min_x, y - min_y);
        for &(node, cell_row, cell_column) in &unit.cells {
            cells.push((node, cell_row + y, cell_column + x));
        }
        width = width.max(x + unit.width);
        height = height.max(y + unit.height);
    }
    let count = chain.len() as f64;
    Unit {
        width,
        height,
        cells,
        layer: chain.iter().map(|unit| unit.layer).sum::<f64>() / count,
        order_key: chain.iter().map(|unit| unit.order_key).sum::<f64>() / count,
        nodes: chain.iter().flat_map(|unit| unit.nodes.clone()).collect(),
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
        let as_row = orientation == BlockOrientation::Row;
        let cells: Vec<(usize, i32, i32)> = fan
            .members
            .iter()
            .enumerate()
            .map(|(position, &member)| {
                if as_row {
                    (member, 0, position as i32)
                } else {
                    (member, position as i32, 0)
                }
            })
            .collect();
        let count = cells.len() as i32;
        let mut unit = Unit {
            width: if as_row { count } else { 1 },
            height: if as_row { 1 } else { count },
            cells,
            layer: units[member_units[0]].layer,
            order_key: member_units
                .iter()
                .map(|&index| units[index].order_key)
                .sum::<f64>()
                / member_units.len() as f64,
            nodes: fan.members.clone(),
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

/// Whether a placement is valid: one cell holds one node, the cells a tall node covers stand under it, fan blocks
/// stand side by side, containers hold no foreign nodes, containers are either nested as a tree or disjoint, flow
/// order holds.
pub fn placement_is_valid(graph: &DiagramGraph, genes: &Genes) -> bool {
    placement_is_valid_among(graph, genes, &vec![true; graph.nodes.len()])
}

/// Validity of a placement of placed nodes only: other nodes occupy no cells, a container frame
/// encloses its placed nodes, a fan block is checked once all its targets are placed.
pub fn placement_is_valid_among(graph: &DiagramGraph, genes: &Genes, placed: &[bool]) -> bool {
    let (row, column) = (&genes.row, &genes.column);
    let mut occupied = HashSet::new();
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
            && !block_cells_valid(graph, row, column, fan)
        {
            return false;
        }
    }
    // Container rectangles with same_size stretching: a stretched frame also accepts no foreign nodes.
    let rects = crate::flows::container_rects_among(graph, genes, placed);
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
    crate::flows::flows_valid_among(graph, genes, &rects, placed)
}

/// Mutation child: a valid one as is; one that broke flow order — after repair. The second value tells
/// whether repair happened: it moves many nodes, so all child routes are routed anew.
pub fn accept(graph: &DiagramGraph, child: Genes) -> Option<(Genes, bool)> {
    use crate::evaluation::stats;
    if placement_is_valid(graph, &child) {
        stats::add(&stats::BUILT_VALID, 1);
        return Some((child, false));
    }
    let repaired = crate::flows::repair(graph, &child, placement_is_valid);
    stats::add(if repaired.is_some() { &stats::BUILT_REPAIRED } else { &stats::BUILT_INVALID }, 1);
    repaired.map(|repaired| (repaired, true))
}

/// Removes empty rows and columns: cells shift left and up.
pub fn squeeze_empty_lines(values: &[i32]) -> Vec<i32> {
    let mut distinct: Vec<i32> = values.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    values
        .iter()
        .map(|value| distinct.binary_search(value).expect("value exists") as i32)
        .collect()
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

    /// Tall nodes: free, in a frame, in a strict column, as a target of a fan. Every placement keeps the cells a
    /// node covers under it, and no node stands in them.
    #[test]
    fn initial_placement_keeps_covered_cells() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},
                         {"id":"e","name":"E"},{"id":"f","name":"F"},{"id":"g","name":"G"}],
               "containers":[{"id":"box","contains":["b","c"]},{"id":"other","contains":["f","g"]}],
               "fans":[{"id":"fan"}],
               "flows":[{"id":"list","kind":"column","items":["d","e"]}],
               "relations":[{"from":"a","to":"b"},{"from":"b","to":"c"},{"from":"c","to":"d"},
                            {"from":"a","to":"f","fan":"fan"},{"from":"a","to":"g","fan":"fan"}]}"#,
        );
        // a 3 cells, b 2, d 2, f 2.
        let graph = DiagramGraph::with_spans(&spec, &[3, 2, 1, 2, 1, 2, 1]).unwrap();
        assert_eq!((graph.real_nodes, graph.nodes.len(), graph.strict_groups), (7, 12, 1));
        assert_eq!(graph.covered_cells(0), 7..9);
        assert_eq!((graph.span_of(0), graph.span_of(2), graph.span_of(8), graph.owner_of(8)), (3, 1, 1, 0));
        // The strict column steps past the cells of its tall item; a fan with a tall target is not a block.
        let list = &graph.rigid_groups[0];
        assert_eq!((&list.nodes, &list.cells, list.height), (&vec![3, 4, 10], &vec![(0, 0), (2, 0), (1, 0)], 3));
        assert!(!graph.fans[0].blockable);
        assert_eq!(graph.rigid_groups.len(), 4);
        let settings = Settings::for_tests();
        for seed in 0..200 {
            let genes = initial_placement(&graph, seed, &settings.placement);
            assert!(placement_is_valid(&graph, &genes), "seed {seed}: {:?} {:?}", genes.row, genes.column);
            assert!(crate::flows::rigid_groups_hold(&graph, &genes), "seed {seed}");
            // A layout file keeps the cells of the nodes; the covered ones come back on reading.
            let mut read = graph.stored_genes(&genes);
            assert_eq!(read.row.len(), 7);
            graph.restore_covered(&mut read);
            assert_eq!((&read.row, &read.column), (&genes.row, &genes.column));
            // A node put into a covered cell is not a valid placement.
            let mut broken = genes.clone();
            (broken.row[2], broken.column[2]) = (genes.row[0] + 1, genes.column[0]);
            assert!(!placement_is_valid(&graph, &broken));
        }
    }
}
