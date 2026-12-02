//! The fan blocks of a placement: which fans stand as blocks, where a block's spine runs and the room it and the
//! labels of fans need in the corridors. A matter of the slots, read by the search and by the routing alike.

use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::hashing::{HashMap, HashSet};
use crate::settings::Settings;
use crate::sizes::RailSizes;
use crate::slots::{Axis, DOWN, LEFT, OPPOSITE_SIDE, RIGHT, Side, UP};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
pub struct FanBlockGeometry {
    /// Target side facing the shared node.
    pub facing_side: Side,
    /// Spine offset from the targets in rails.
    pub spine_offset: i32,
}

/// Fan blocks of a candidate and the room their spines need in corridors.
pub struct FanPlan {
    pub blocks: BTreeMap<usize, FanBlockGeometry>,
    /// By axis: the rails the spines need in the corridors between columns and between rows.
    pub corridor_rails: [HashMap<i32, i32>; 2],
}

/// Fan is a block in this candidate: can be a block, is not split and not loose.
pub fn is_block(graph: &DiagramGraph, genes: &Genes, fan: usize) -> bool {
    graph.fans[fan].blockable && !genes.is_fan_split(fan) && !genes.is_fan_loose(fan)
}

pub fn block_fans(graph: &DiagramGraph, genes: &Genes) -> Vec<usize> {
    (0..graph.fans.len())
        .filter(|&fan| is_block(graph, genes, fan))
        .collect()
}

/// Fan block that contains a node.
pub fn block_of_node(graph: &DiagramGraph, genes: &Genes, node: usize) -> Option<usize> {
    block_fans(graph, genes)
        .into_iter()
        .find(|&fan| graph.fans[fan].members.contains(&node))
}

/// Block targets stand side by side in one column or row in fan order (forward or reverse). In a column a target
/// starts right below the slots the previous one covers; in a row the tops of the targets stand on one row.
pub fn block_slots_valid(graph: &DiagramGraph, row: &[i32], column: &[i32], fan: usize) -> bool {
    let members = &graph.fans[fan].members;
    if members.len() < 2 {
        return true;
    }
    let same_column = members
        .iter()
        .all(|&member| column[member] == column[members[0]]);
    let same_row = members.iter().all(|&member| row[member] == row[members[0]]);
    if same_column {
        let forward = members.windows(2).all(|pair| row[pair[1]] == row[pair[0]] + graph.span_of(pair[0]));
        let backward = members.windows(2).all(|pair| row[pair[0]] == row[pair[1]] + graph.span_of(pair[1]));
        return forward || backward;
    }
    if !same_row {
        return false;
    }
    let step = column[members[1]] - column[members[0]];
    (step == 1 || step == -1) && members.windows(2).all(|pair| column[pair[1]] - column[pair[0]] == step)
}

/// The axis the targets of a block follow one another along — `Down` a column, `Right` a row —, the target side facing the
/// shared node and the corridor of the spine, across that axis.
/// Column right of the shared node — enter from the left; left of it — from the right; same column — from the left.
/// Row below the shared node — enter from the top; above — from the bottom; same row — from the top.
fn block_orientation(graph: &DiagramGraph, row: &[i32], column: &[i32], fan: usize) -> (Axis, Side, i32) {
    let members = &graph.fans[fan].members;
    let common = graph.fans[fan].common_node;
    if members.iter().all(|&member| column[member] == column[members[0]]) {
        let members_column = column[members[0]];
        if members_column >= column[common] {
            (Axis::Down, LEFT, members_column)
        } else {
            (Axis::Down, RIGHT, members_column + 1)
        }
    } else {
        let members_row = row[members[0]];
        if members_row >= row[common] {
            (Axis::Right, UP, members_row)
        } else {
            // From below the spine runs under the lowest target: after the slots the tallest one covers.
            (Axis::Right, DOWN, members_row + members.iter().map(|&member| graph.span_of(member)).max().unwrap_or(1))
        }
    }
}

/// Block geometry of a candidate. The spine runs outside the frames holding the targets when the shared node
/// is not in them: offset at least that frame's padding plus a gap.
pub fn plan_fan_blocks(
    graph: &DiagramGraph,
    genes: &Genes,
    sizes: &RailSizes,
    settings: &Settings,
) -> FanPlan {
    let mut plan = FanPlan {
        blocks: BTreeMap::new(),
        corridor_rails: [HashMap::default(), HashMap::default()],
    };
    let blocks: Vec<usize> = block_fans(graph, genes)
        .into_iter()
        .filter(|&fan| block_slots_valid(graph, &genes.row, &genes.column, fan))
        .collect();
    if blocks.is_empty() {
        return plan;
    }
    let rects = crate::flows::all_bound_rects(graph, genes);
    let frames = if graph.containers.is_empty() {
        Vec::new()
    } else {
        sizes.frame_offsets(graph, &rects, None)
    };
    // The widest padding on a side of the frames around one node that do not hold the other.
    let padding = |node: usize, other: usize, side: Side| -> f64 {
        let shared: HashSet<usize> = graph.nodes[other].container_chain.iter().copied().collect();
        graph.nodes[node]
            .container_chain
            .iter()
            .take_while(|container| !shared.contains(container))
            .map(|&container| {
                let frame = &frames[container];
                [frame.right, frame.bottom, frame.left, frame.top][side]
            })
            .fold(0.0, f64::max)
    };
    for fan in blocks {
        let (orientation, facing_side, corridor_index) = block_orientation(graph, &genes.row, &genes.column, fan);
        let label_offset = spine_offset_for_labels(graph, fan, orientation, sizes, settings);
        let (common, first) = (graph.fans[fan].common_node, graph.fans[fan].members[0]);
        // The frames around the targets and not around the shared node stand between the targets and the spine.
        let frame_rails = padding(first, common, facing_side);
        let spine_offset = if frame_rails > 0.0 {
            (frame_rails
                + (sizes.frame_clearance + sizes.route_clearance as f64).max(label_offset as f64))
            .ceil() as i32
        } else {
            label_offset
        };
        plan.blocks.insert(
            fan,
            FanBlockGeometry {
                facing_side,
                spine_offset,
            },
        );
        // The spine runs along the targets, in a corridor across their axis.
        let needs = &mut plan.corridor_rails[orientation.other() as usize];
        let trunk = trunk_room_for_label(graph, fan, orientation, sizes, settings);
        // Those around the shared node and not around the targets stand on the far side of the corridor.
        let far_frames = padding(common, first, OPPOSITE_SIDE[facing_side]).ceil() as i32;
        let need = needs.entry(corridor_index).or_insert(0);
        *need = (*need).max(spine_offset + settings.search.fan_spine_clearance.max(trunk) + far_frames);
    }
    plan
}

/// Room for relation labels between neighbouring columns: the corridor holds the whole label.
/// Relations of fan blocks do not count: their label sits on a branch and is included in the spine offset.
pub fn label_corridor_needs(
    graph: &DiagramGraph,
    genes: &Genes,
    sizes: &RailSizes,
    settings: &Settings,
    block_fans: &BTreeMap<usize, FanBlockGeometry>,
) -> HashMap<i32, i32> {
    let mut needs = HashMap::default();
    for edge in &graph.edges {
        let Some(length) = label_length(sizes, edge.label.as_deref(), edge.technology.as_deref(), true, settings) else {
            continue;
        };
        if edge.fan.is_some_and(|fan| block_fans.contains_key(&fan)) {
            continue;
        }
        let column_delta = genes.column[edge.target] - genes.column[edge.source];
        if column_delta.abs() != 1 {
            continue;
        }
        let corridor = genes.column[edge.source].max(genes.column[edge.target]);
        // A label may sit over the straight piece at the source; the target keeps room for the arrowhead.
        let rails = (length + sizes.port_straight as f64).ceil() as i32;
        let need = needs.entry(corridor).or_insert(0);
        *need = (*need).max(rails);
    }
    // A fan of several looks is no block, yet its lines leave by one port and run one trunk: its shared label keeps
    // the room on the trunk a block's label has, in the corridor next to the shared node its ends stand across.
    for fan in &graph.fans {
        let several_looks = fan.edges.iter().any(|&edge| graph.edges[edge].group != graph.edges[fan.edges[0]].group);
        if !several_looks {
            continue;
        }
        let Some(length) = label_length(sizes, fan.label.as_deref(), fan.technology.as_deref(), true, settings) else {
            continue;
        };
        let hub = genes.column[fan.common_node];
        let rails = (length + sizes.port_straight as f64).ceil() as i32;
        for delta in [-1, 1] {
            if fan.members.iter().any(|&member| genes.column[member] - hub == delta) {
                let need = needs.entry(hub.max(hub + delta)).or_insert(0);
                *need = (*need).max(rails);
            }
        }
    }
    needs
}

/// The length a label takes along a line, rails: its wrap variant shortest along the line — long labels do not spread
/// the diagram — and `labels.end_inset` at both ends. `horizontal` — the line runs across columns. None — no label.
fn label_length(sizes: &RailSizes, label: Option<&str>, technology: Option<&str>, horizontal: bool, settings: &Settings) -> Option<f64> {
    let shapes = sizes.edge_label_shapes(label, technology);
    let along = shapes.iter().map(|shape| if horizontal { shape.width } else { shape.height }).reduce(f64::min)?;
    Some(along + 2.0 * settings.labels.end_inset)
}

/// The length a branch needs for the own label of a relation, in rails: its `label_length` and a rail. `horizontal` —
/// the branch runs across columns. None — the relation has no label.
pub fn branch_label_rails(
    graph: &DiagramGraph,
    edge: usize,
    horizontal: bool,
    sizes: &RailSizes,
    settings: &Settings,
) -> Option<i32> {
    let edge = &graph.edges[edge];
    let length = label_length(sizes, edge.label.as_deref(), edge.technology.as_deref(), horizontal, settings)?;
    Some((length + 1.0).ceil() as i32)
}

/// The fan has a shared label to draw: a label or a technology, and a relation without a label of its own to carry it.
pub fn has_shared_label(graph: &DiagramGraph, fan: usize) -> bool {
    let fan = &graph.fans[fan];
    (fan.label.is_some() || fan.technology.is_some()) && fan.edges.iter().any(|&edge| !graph.edges[edge].has_label())
}

/// Spine offset from the targets in rails: fan relation labels sit on the branches.
fn spine_offset_for_labels(
    graph: &DiagramGraph,
    fan: usize,
    orientation: Axis,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    let mut need = sizes.port_straight + 1;
    for &edge in &graph.fans[fan].edges {
        if let Some(rails) = branch_label_rails(graph, edge, orientation == Axis::Down, sizes, settings) {
            need = need.max(rails);
        }
    }
    need
}

/// Room for the fan's shared label on the trunk, between the shared node and the spine, in rails; 0 without the
/// price `score.costs.fan_label_off_trunk` or without a shared label. The wrap variant shortest along the trunk counts.
fn trunk_room_for_label(
    graph: &DiagramGraph,
    fan: usize,
    orientation: Axis,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    if !(settings.score.costs.fan_label_off_trunk > 0.0) || !has_shared_label(graph, fan) {
        return 0;
    }
    let fan = &graph.fans[fan];
    label_length(sizes, fan.label.as_deref(), fan.technology.as_deref(), orientation == Axis::Down, settings)
        .map_or(0, |length| (length + 2.0 * sizes.label_clearance).ceil() as i32)
}
