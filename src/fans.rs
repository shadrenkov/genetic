//! Fan block: fan targets stand in a column or row side by side and are routed in one operation.
//!
//! Block geometry: shared node → trunk → spine along the targets → branch into each target's port on the side
//! facing the shared node. The spine keeps an offset from the targets: a straight piece at the port, or, if the
//! fan relations have their own labels, the length of the longest label so it fits on the branch.
//! A split fan (gene split_fans) is plain relations: targets move one by one, the score penalises splitting.

use crate::genes::Genes;
use crate::graph::DiagramGraph;
use crate::settings::Settings;
use crate::sizes::RailSizes;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockOrientation {
    Column,
    Row,
}

#[derive(Debug, Clone, Copy)]
pub struct FanBlockGeometry {
    /// Target side facing the shared node: 0 right, 1 bottom, 2 left, 3 top.
    pub facing_side: usize,
    /// Spine offset from the targets in rails.
    pub spine_offset: i32,
}

/// Fan blocks of a candidate and the room their spines need in corridors.
pub struct FanPlan {
    pub blocks: BTreeMap<usize, FanBlockGeometry>,
    pub column_corridor_rails: HashMap<i32, i32>,
    pub row_corridor_rails: HashMap<i32, i32>,
}

/// Fan is a block in this candidate: can be a block and is not split.
pub fn is_block(graph: &DiagramGraph, genes: &Genes, fan: usize) -> bool {
    graph.fans[fan].blockable && !genes.is_fan_split(fan)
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

/// Block targets stand side by side in one column or row in fan order (forward or reverse).
pub fn block_cells_valid(graph: &DiagramGraph, row: &[i32], column: &[i32], fan: usize) -> bool {
    let members = &graph.fans[fan].members;
    if members.len() < 2 {
        return true;
    }
    let same_column = members
        .iter()
        .all(|&member| column[member] == column[members[0]]);
    let same_row = members.iter().all(|&member| row[member] == row[members[0]]);
    if !same_column && !same_row {
        return false;
    }
    let axis = if same_column { row } else { column };
    let step = axis[members[1]] - axis[members[0]];
    if step != 1 && step != -1 {
        return false;
    }
    members
        .windows(2)
        .all(|pair| axis[pair[1]] - axis[pair[0]] == step)
}

/// Block orientation and the target side facing the shared node.
/// Column right of the shared node — enter from the left; left of it — from the right; same column — from the left.
/// Row below the shared node — enter from the top; above — from the bottom; same row — from the top.
pub fn block_orientation(
    graph: &DiagramGraph,
    row: &[i32],
    column: &[i32],
    fan: usize,
) -> (BlockOrientation, usize, bool, i32) {
    let members = &graph.fans[fan].members;
    let common = graph.fans[fan].common_node;
    if members
        .iter()
        .all(|&member| column[member] == column[members[0]])
    {
        let members_column = column[members[0]];
        let facing_side = if members_column >= column[common] {
            2
        } else {
            0
        };
        let corridor = if facing_side == 2 {
            members_column
        } else {
            members_column + 1
        };
        (BlockOrientation::Column, facing_side, true, corridor)
    } else {
        let members_row = row[members[0]];
        let facing_side = if members_row >= row[common] { 3 } else { 1 };
        let corridor = if facing_side == 3 {
            members_row
        } else {
            members_row + 1
        };
        (BlockOrientation::Row, facing_side, false, corridor)
    }
}

/// Spine offset from the targets in rails: fan relation labels sit on the branches.
fn spine_offset_for_labels(
    graph: &DiagramGraph,
    fan: usize,
    orientation: BlockOrientation,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    let mut need = (sizes.port_straight + 1) as f64;
    for &edge in &graph.fans[fan].edges {
        let edge = &graph.edges[edge];
        // The wrap variant shortest along the branch: long labels do not spread the diagram.
        let Some(along) = sizes
            .edge_label_shapes(edge.label.as_deref(), edge.technology.as_deref())
            .iter()
            .map(|shape| {
                if orientation == BlockOrientation::Column {
                    shape.width
                } else {
                    shape.height
                }
            })
            .reduce(f64::min)
        else {
            continue;
        };
        need = need.max((along + 2.0 * settings.labels.end_inset + 1.0).ceil());
    }
    need as i32
}

/// The fan has a shared label to draw: a label or a technology, and a relation without a label of its own to carry it.
pub fn has_shared_label(graph: &DiagramGraph, fan: usize) -> bool {
    let fan = &graph.fans[fan];
    (fan.label.is_some() || fan.technology.is_some()) && fan.edges.iter().any(|&edge| !graph.edges[edge].has_label())
}

/// Warnings for fans whose shared label or technology is never drawn: every relation of the fan has a label or a
/// technology of its own. One text per such fan.
pub fn suppressed_label_warnings(graph: &DiagramGraph) -> Vec<String> {
    let mut warnings = Vec::new();
    for fan in &graph.fans {
        if (fan.label.is_none() && fan.technology.is_none()) || fan.edges.is_empty() {
            continue;
        }
        if !fan.edges.iter().all(|&edge| graph.edges[edge].has_label()) {
            continue;
        }
        let owners: Vec<String> = fan
            .edges
            .iter()
            .map(|&edge| {
                let edge = &graph.edges[edge];
                let kind = match (edge.label.is_some(), edge.technology.is_some()) {
                    (true, true) => "label and technology",
                    (true, false) => "label",
                    _ => "technology",
                };
                format!("{}: {kind}", edge.id)
            })
            .collect();
        warnings.push(format!(
            "fan \"{}\": shared label is not drawn — every relation has its own label or technology ({}); drop them from the relations or the shared label from the fan",
            fan.id,
            owners.join(", ")
        ));
    }
    warnings
}

/// Room for the fan's shared label on the root, between the shared node and the spine, in rails; 0 without the
/// price `score.costs.fan_label_leaf` or without a shared label. The wrap variant shortest along the root counts.
fn root_room_for_label(
    graph: &DiagramGraph,
    fan: usize,
    orientation: BlockOrientation,
    sizes: &RailSizes,
    settings: &Settings,
) -> i32 {
    if !(settings.score.costs.fan_label_leaf > 0.0) || !has_shared_label(graph, fan) {
        return 0;
    }
    let fan = &graph.fans[fan];
    sizes
        .edge_label_shapes(fan.label.as_deref(), fan.technology.as_deref())
        .iter()
        .map(|shape| if orientation == BlockOrientation::Column { shape.width } else { shape.height })
        .reduce(f64::min)
        .map_or(0, |along| (along + 2.0 * settings.labels.end_inset + 2.0 * sizes.label_clearance).ceil() as i32)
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
        column_corridor_rails: HashMap::new(),
        row_corridor_rails: HashMap::new(),
    };
    let blocks: Vec<usize> = block_fans(graph, genes)
        .into_iter()
        .filter(|&fan| block_cells_valid(graph, &genes.row, &genes.column, fan))
        .collect();
    if blocks.is_empty() {
        return plan;
    }
    let rects = crate::flows::container_rects(graph, genes);
    let frames = if graph.containers.is_empty() {
        Vec::new()
    } else {
        sizes.frame_offsets(graph, &rects, None)
    };
    for fan in blocks {
        let (orientation, facing_side, corridor_between_columns, corridor_index) =
            block_orientation(graph, &genes.row, &genes.column, fan);
        let label_offset = spine_offset_for_labels(graph, fan, orientation, sizes, settings);
        let common_chain: HashSet<usize> = graph.nodes[graph.fans[fan].common_node]
            .container_chain
            .iter()
            .copied()
            .collect();
        let mut frame_rails: f64 = 0.0;
        for &container in &graph.nodes[graph.fans[fan].members[0]].container_chain {
            if common_chain.contains(&container) {
                break;
            }
            let frame = &frames[container];
            let side_offset = [frame.right, frame.bottom, frame.left, frame.top][facing_side];
            frame_rails = frame_rails.max(side_offset);
        }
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
        let needs = if corridor_between_columns {
            &mut plan.column_corridor_rails
        } else {
            &mut plan.row_corridor_rails
        };
        let root = root_room_for_label(graph, fan, orientation, sizes, settings);
        let need = needs.entry(corridor_index).or_insert(0);
        *need = (*need).max(spine_offset + settings.search.fan_spine_clearance.max(root));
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
    let mut needs = HashMap::new();
    for edge in &graph.edges {
        // The narrowest wrap variant: long labels do not widen corridors.
        let Some(width) = sizes
            .edge_label_shapes(edge.label.as_deref(), edge.technology.as_deref())
            .iter()
            .map(|shape| shape.width)
            .reduce(f64::min)
        else {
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
        let rails =
            (width + 2.0 * settings.labels.end_inset + sizes.port_straight as f64).ceil() as i32;
        let need = needs.entry(corridor).or_insert(0);
        *need = (*need).max(rails);
    }
    needs
}

#[cfg(test)]
mod warning_tests {
    use super::*;
    use crate::spec::tests::spec_from_json;

    fn warnings(relations: &str) -> Vec<String> {
        let spec = spec_from_json(&format!(
            r#"{{"nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B"}},{{"id":"c","name":"C"}}],
               "fans":[{{"id":"f","label":"shared"}}],"relations":[{relations}]}}"#
        ));
        suppressed_label_warnings(&DiagramGraph::from_spec(&spec).unwrap())
    }

    #[test]
    fn warns_when_every_relation_has_own_label() {
        let found = warnings(
            r#"{"id":"r1","from":"a","to":"b","fan":"f","technology":"HTTP"},{"id":"r2","from":"a","to":"c","fan":"f","label":"x"}"#,
        );
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("fan \"f\"") && found[0].contains("r1: technology, r2: label"));
    }

    #[test]
    fn silent_when_one_relation_is_bare() {
        let found = warnings(
            r#"{"id":"r1","from":"a","to":"b","fan":"f","technology":"HTTP"},{"id":"r2","from":"a","to":"c","fan":"f"}"#,
        );
        assert!(found.is_empty());
    }
}
