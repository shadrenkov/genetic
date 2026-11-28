//! Layout genes: what the search changes. Node slots, extra corridor rails, routing order and
//! seed, forbidden port sides and ports, split fans, loose fans, hub sides of fans, relations split at their source. Everything
//! else is computed from the genes.

use crate::slots::{Axis, Side};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RoutingOrder {
    PrimaryFirst,
    FansFirst,
    LongFirst,
    DegreeFirst,
    Random,
}

pub const ALL_ROUTING_ORDERS: [RoutingOrder; 5] = [
    RoutingOrder::PrimaryFirst,
    RoutingOrder::FansFirst,
    RoutingOrder::LongFirst,
    RoutingOrder::DegreeFirst,
    RoutingOrder::Random,
];

/// Port sides a relation avoids, by their numbers: 0 right, 1 bottom, 2 left, 3 top.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvoidedSides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outgoing: Vec<Side>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incoming: Vec<Side>,
}

/// Port offsets a relation avoids at its source and at its target, in rails from the start of the side: with more
/// than one port on a side.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvoidedPorts {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target: Vec<i32>,
    /// The one port the relation may take at its source, by side and offset: set by the chain level moves of
    /// `search.final_chain_ports`, so a band of a chain takes the chain's level. None — any port not avoided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_pin: Option<(usize, i32)>,
    /// The same at its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pin: Option<(usize, i32)>,
}

/// The hub side of a fan tree whose lines take whichever side of the shared node each likes, drawn to the lines laid
/// before them: two trunks may come out.
pub const FREE_HUB_SIDE: u8 = 4;
/// The shape of a fan tree that is no tree: its lines routed one by one, farthest end first, none drawn to another.
pub const SEPARATE_LINES: u8 = 5;
/// Added to the hub side of a fan tree in the genes when its lines were laid nearest end first.
pub const NEAREST_FIRST: u8 = 8;
/// Added to the hub side of a loose fan's tree in the genes when its ends were entered by the sides facing that side.
pub const FACING_ENDS: u8 = 16;
/// Added to the hub side of a fan tree when it is a cross: each end entered by the side that faces the trunk —
/// a member beside the trunk by its side toward it, one straight beyond the shared node by the side facing back.
pub const CROSS_ENDS: u8 = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Genes {
    /// Slot row of each node: the top slot of a tall one. After the nodes come the slots tall nodes cover, each
    /// under its node; a layout file keeps the nodes only.
    pub row: Vec<i32>,
    /// Slot column of each node and, after the nodes, of each covered slot.
    pub column: Vec<i32>,
    /// Extra rails of the corridor before the column with this index.
    pub extra_column_rails: Vec<i32>,
    /// Extra rails of the corridor before the row with this index.
    pub extra_row_rails: Vec<i32>,
    pub routing_order: RoutingOrder,
    pub routing_seed: u32,
    /// Forbidden sides by relation index.
    pub avoided_sides: BTreeMap<usize, AvoidedSides>,
    /// Fans whose relations are routed one by one instead of as a block.
    pub split_fans: Vec<usize>,
    /// Fans that could be blocks and are not: the members stand one by one, where a flow puts them, and the fan is
    /// routed as one tree, like a fan that can not be a block, without the price of a split. Sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose_fans: Vec<usize>,
    /// Kind of each flow in this layout: for `auto`, the one chosen by the search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow_kinds: Vec<crate::flows::FlowKind>,
    /// Relations whose first turn takes the rail nearer to the source, sorted: see `evaluation::evaluate_within`. The
    /// routing decides the set, and `reroute swap-ports` adds to it; the layout that is kept takes it from its
    /// evaluation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub split_at_source: Vec<usize>,
    /// Side of the shared node a fan routed as one tree leaves or enters by, by fan index: 0 right, 1 bottom, 2 left,
    /// 3 top, `FREE_HUB_SIDE` — each line by the side it likes, `SEPARATE_LINES` — the lines one by one; plus
    /// `NEAREST_FIRST` when the nearest end was routed first, and `FACING_ENDS` when every end of a loose fan was
    /// entered by the side facing the hub side. The routing chooses it; while the genes keep it, the
    /// tree takes the parent's paths in that order or routes that side alone. A move that routes the fan's relations
    /// anew for other slots drops it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fan_hub_sides: BTreeMap<usize, u8>,
    /// Forbidden port offsets by relation index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub avoided_ports: BTreeMap<usize, AvoidedPorts>,
    /// Pairs of relations `(first, then)`: `first` is routed just before `then` when the routing order puts it after
    /// it — set by `reroute swap-ports`, so the line that goes on further takes the inner rail.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routed_before: Vec<(usize, usize)>,
    /// By fan routed as one tree: how many rails the members' turn onto the trunk stands at least from the members'
    /// side of its corridor — set by the correction `reroute trunk`, so the pieces before the trunk hold their labels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trunk_offsets: BTreeMap<usize, i32>,
    /// Relations whose routes the child routes anew; the rest are taken from the parent.
    #[serde(skip)]
    pub changed_edges: Vec<usize>,
    /// Relations that keep the parent's path over the hubs on another port of the same side: (relation, the port
    /// key it took, the port key it takes) — set by `reroute swap-ports`, for the child alone.
    #[serde(skip)]
    pub moved_ports: Vec<(usize, (usize, usize, i32), (usize, usize, i32))>,
    /// Move that produced the candidate: for the search report.
    #[serde(skip)]
    pub operation: String,
    /// Defect or reason for the move: for the search report.
    #[serde(skip)]
    pub cause: String,
    /// The defect row and the move of it the search picked: for the statistics of the defect table.
    #[serde(skip)]
    pub picked: String,
    /// With `GENETIC_STATS`: the moves from the seed layout to this one, a line per move.
    #[serde(skip)]
    pub path: String,
    /// Columns and rows normalize removed before the slots since the copy from the parent: the parent's routes move
    /// by the same amount.
    #[serde(skip)]
    pub shift: (i32, i32),
}

impl Genes {
    /// The genes of nodes in these slots, routed in this order with this seed; nothing else set.
    pub fn new(row: Vec<i32>, column: Vec<i32>, routing_order: RoutingOrder, routing_seed: u32) -> Genes {
        Genes {
            row,
            column,
            extra_column_rails: Vec::new(),
            extra_row_rails: Vec::new(),
            routing_order,
            routing_seed,
            avoided_sides: BTreeMap::new(),
            split_fans: Vec::new(),
            loose_fans: Vec::new(),
            flow_kinds: Vec::new(),
            split_at_source: Vec::new(),
            fan_hub_sides: BTreeMap::new(),
            avoided_ports: BTreeMap::new(),
            routed_before: Vec::new(),
            trunk_offsets: BTreeMap::new(),
            changed_edges: Vec::new(),
            moved_ports: Vec::new(),
            operation: String::new(),
            cause: String::new(),
            picked: String::new(),
            path: String::new(),
            shift: (0, 0),
        }
    }

    /// Copy of the genes for a child: without the changed-relations list and the move description.
    pub fn child(&self) -> Genes {
        Genes {
            changed_edges: Vec::new(),
            moved_ports: Vec::new(),
            operation: String::new(),
            cause: String::new(),
            picked: String::new(),
            path: String::new(),
            shift: (0, 0),
            ..self.clone()
        }
    }

    /// The placement alone — the slots, the flow kinds, the split and the loose fans —, every routing choice dropped:
    /// what a picture's routes are laid from (`evolution::lay`). An end pinned to a port (`AvoidedPorts::source_pin`,
    /// `target_pin`) stays: a given of the layout, a neighbour's constraint kept without its node.
    pub fn placement_only(&self) -> Genes {
        let pins: BTreeMap<usize, AvoidedPorts> = self
            .avoided_ports
            .iter()
            .filter(|(_, ports)| ports.source_pin.is_some() || ports.target_pin.is_some())
            .map(|(&edge, ports)| (edge, AvoidedPorts { source_pin: ports.source_pin, target_pin: ports.target_pin, ..AvoidedPorts::default() }))
            .collect();
        Genes {
            extra_column_rails: Vec::new(),
            extra_row_rails: Vec::new(),
            routing_order: RoutingOrder::PrimaryFirst,
            routing_seed: 1,
            avoided_sides: BTreeMap::new(),
            split_at_source: Vec::new(),
            fan_hub_sides: BTreeMap::new(),
            avoided_ports: pins,
            routed_before: Vec::new(),
            trunk_offsets: BTreeMap::new(),
            ..self.child()
        }
    }

    /// Rows and columns start at zero: leading empty rows and columns are removed,
    /// going negative shifts everything. Extra corridor rails shift with the slots.
    pub fn normalize(&mut self) {
        let first = |values: &[i32]| *values.iter().min().expect("there are nodes");
        let (first_column, first_row) = (first(&self.column), first(&self.row));
        self.shift = (self.shift.0 + first_column, self.shift.1 + first_row);
        for (axis, first) in [(Axis::Down, first_row), (Axis::Right, first_column)] {
            if first != 0 {
                for value in self.along_mut(axis) {
                    *value -= first;
                }
                let rails = self.rails_mut(axis);
                *rails = shift_rails(rails, first);
            }
        }
    }

    /// The slots of the nodes along an axis: their columns along `Right`, their rows along `Down`.
    pub fn along(&self, axis: Axis) -> &Vec<i32> {
        axis.pick(&self.column, &self.row)
    }

    pub fn along_mut(&mut self, axis: Axis) -> &mut Vec<i32> {
        axis.pick(&mut self.column, &mut self.row)
    }

    /// The extra rails of the corridors before the lines along an axis.
    pub fn rails(&self, axis: Axis) -> &Vec<i32> {
        axis.pick(&self.extra_column_rails, &self.extra_row_rails)
    }

    pub fn rails_mut(&mut self, axis: Axis) -> &mut Vec<i32> {
        axis.pick(&mut self.extra_column_rails, &mut self.extra_row_rails)
    }

    /// Layout composition: relative order of nodes by rows and columns. Same composition —
    /// same layout up to empty rows and columns.
    pub fn composition(&self) -> String {
        fn ranks(values: &[i32]) -> String {
            let mut distinct: Vec<i32> = values.to_vec();
            distinct.sort_unstable();
            distinct.dedup();
            values
                .iter()
                .map(|value| {
                    distinct
                        .binary_search(value)
                        .expect("value exists")
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join(",")
        }
        format!("{}|{}", ranks(&self.row), ranks(&self.column))
    }

    /// Node in a slot, or None.
    pub fn node_at(&self, row: i32, column: i32) -> Option<usize> {
        (0..self.row.len()).find(|&node| self.row[node] == row && self.column[node] == column)
    }

    pub fn is_fan_split(&self, fan: usize) -> bool {
        self.split_fans.contains(&fan)
    }

    pub fn is_fan_loose(&self, fan: usize) -> bool {
        self.loose_fans.contains(&fan)
    }

    pub fn total_extra_rails(&self) -> i32 {
        self.extra_column_rails.iter().sum::<i32>() + self.extra_row_rails.iter().sum::<i32>()
    }
}

/// Shift of the extra rail list when slots shift by `shift`: a negative first index adds empty corridors at the start.
fn shift_rails(rails: &[i32], shift: i32) -> Vec<i32> {
    if shift < 0 {
        let mut out = vec![0; (-shift) as usize];
        out.extend_from_slice(rails);
        out
    } else {
        rails.iter().skip(shift as usize).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn genes(row: Vec<i32>, column: Vec<i32>) -> Genes {
        Genes { extra_column_rails: vec![1, 2, 3], ..Genes::new(row, column, RoutingOrder::PrimaryFirst, 1) }
    }

    #[test]
    fn normalize_moves_slots_and_rails_to_zero() {
        let mut shifted = genes(vec![2, 3], vec![1, 2]);
        shifted.normalize();
        assert_eq!(shifted.row, vec![0, 1]);
        assert_eq!(shifted.column, vec![0, 1]);
        assert_eq!(shifted.extra_column_rails, vec![2, 3]);
        let mut negative = genes(vec![0, 0], vec![-1, 0]);
        negative.normalize();
        assert_eq!(negative.column, vec![0, 1]);
        assert_eq!(negative.extra_column_rails, vec![0, 1, 2, 3]);
    }

    #[test]
    fn composition_ignores_gaps() {
        assert_eq!(
            genes(vec![0, 5], vec![0, 0]).composition(),
            genes(vec![0, 1], vec![3, 3]).composition()
        );
    }
}
