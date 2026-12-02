//! Layout genes: what the search changes and a layout file keeps — node slots, split and loose fans, flow kinds, pinned
//! ports. A laying adds the state the routes of the genes are laid under: added rails, forbidden sides and ports, hub
//! sides of fans, relations split at their source. Everything else is computed from them.

use crate::slots::{Axis, Side};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

/// The port an end of a relation must take, by side and offset: a given of the placement — the level of a band
/// chain the laying chose, or a neighbour's constraint a cut of a picture keeps without its node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortPins {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_pin: Option<(usize, i32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pin: Option<(usize, i32)>,
}

/// The placement: what the search changes and a layout file keeps. Its routes are laid from it (`Laying`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Genes {
    /// Slot row of each node: the top slot of a tall one. After the nodes come the slots tall nodes cover, each
    /// under its node; a layout file keeps the nodes only.
    pub row: Vec<i32>,
    /// Slot column of each node and, after the nodes, of each covered slot.
    pub column: Vec<i32>,
    /// Fans whose relations are routed one by one instead of as a block.
    pub split_fans: Vec<usize>,
    /// Fans that could be blocks and are not: the members stand one by one, where a flow puts them, and the fan is
    /// routed as one tree, like a fan that can not be a block, without the price of a split. Sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose_fans: Vec<usize>,
    /// Kind of each flow in this layout: for `auto`, the one chosen by the search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow_kinds: Vec<crate::flows::FlowKind>,
    /// The ports ends are pinned to, by relation index. Inside a `Laying` they stand among its avoided ports.
    #[serde(rename = "avoided_ports", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pins: BTreeMap<usize, PortPins>,
    /// The seed of the initial layout this one descends from: layouts of two origins are two layouts to the search's
    /// sets of known layouts, though their placements lay alike. A layout read from a file has the origin 1.
    #[serde(skip, default = "first_origin")]
    pub origin: u32,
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
}

impl Genes {
    /// The genes of nodes in these slots; nothing else set.
    pub fn new(row: Vec<i32>, column: Vec<i32>) -> Genes {
        Genes {
            row,
            column,
            split_fans: Vec::new(),
            loose_fans: Vec::new(),
            flow_kinds: Vec::new(),
            pins: BTreeMap::new(),
            origin: FIRST_ORIGIN,
            operation: String::new(),
            cause: String::new(),
            picked: String::new(),
            path: String::new(),
        }
    }

    /// Rows and columns start at zero: leading empty rows and columns are removed, going negative shifts everything.
    /// The first column and row before, now zero.
    pub fn normalize(&mut self) -> (i32, i32) {
        let first = |values: &[i32]| *values.iter().min().expect("there are nodes");
        let (first_column, first_row) = (first(&self.column), first(&self.row));
        for (axis, first) in [(Axis::Down, first_row), (Axis::Right, first_column)] {
            if first != 0 {
                for value in self.along_mut(axis) {
                    *value -= first;
                }
            }
        }
        (first_column, first_row)
    }

    /// The slots of the nodes along an axis: their columns along `Right`, their rows along `Down`.
    pub fn along(&self, axis: Axis) -> &Vec<i32> {
        axis.pick(&self.column, &self.row)
    }

    pub fn along_mut(&mut self, axis: Axis) -> &mut Vec<i32> {
        axis.pick(&mut self.column, &mut self.row)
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
}

/// A placement and the state its routes are laid under: the rails added to its corridors, the restrictions of the
/// correction loop, the routing's own choices a child takes from its parent, and which routes a child lays anew. Never
/// written: a layout file keeps the placement alone, and a picture's routes are its placement laid afresh.
#[derive(Debug, Clone, Serialize)]
pub struct Laying {
    pub genes: Genes,
    /// Extra rails of the corridor before the column with this index.
    pub extra_column_rails: Vec<i32>,
    /// Extra rails of the corridor before the row with this index.
    pub extra_row_rails: Vec<i32>,
    /// Forbidden sides by relation index.
    pub avoided_sides: BTreeMap<usize, AvoidedSides>,
    /// Relations whose first turn takes the rail nearer to the source, sorted: see `evaluation::evaluate_within`. The
    /// routing decides the set, and `reroute swap-ports` adds to it; the layout that is kept takes it from its
    /// evaluation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub split_at_source: Vec<usize>,
    /// Side of the shared node a fan routed as one tree leaves or enters by, by fan index: 0 right, 1 bottom, 2 left,
    /// 3 top, `FREE_HUB_SIDE` — each line by the side it likes, `SEPARATE_LINES` — the lines one by one; plus
    /// `NEAREST_FIRST` when the nearest end was routed first, and `FACING_ENDS` when every end of a loose fan was
    /// entered by the side facing the hub side. The routing chooses it; while the laying keeps it, the tree takes the
    /// parent's paths in that order or routes that side alone. A move that routes the fan's relations anew for other
    /// slots drops it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fan_hub_sides: BTreeMap<usize, u8>,
    /// Forbidden port offsets by relation index, and the pins of the placement.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub avoided_ports: BTreeMap<usize, AvoidedPorts>,
    /// Pairs of relations `(first, then)`: `first` is routed just before `then` when the routing order puts it after
    /// it — set by `reroute swap-ports`, so the line that goes on further takes the inner rail.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub routed_before: Vec<(usize, usize)>,
    /// By fan routed as one tree: how many rails the members' turn onto the trunk stands at least from the members'
    /// side of its corridor — set by the correction `reroute trunk`, so the pieces before the trunk hold their labels.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub trunk_offsets: BTreeMap<usize, i32>,
    /// Relations whose routes the child routes anew; the rest are taken from the parent.
    #[serde(skip)]
    pub changed_edges: Vec<usize>,
    /// Relations that keep the parent's path over the hubs on another port of the same side: (relation, the port
    /// key it took, the port key it takes) — set by `reroute swap-ports`, for the child alone.
    #[serde(skip)]
    pub moved_ports: Vec<(usize, (usize, usize, i32), (usize, usize, i32))>,
    /// Columns and rows normalize removed before the slots since the copy from the parent: the parent's routes move
    /// by the same amount.
    #[serde(skip)]
    pub shift: (i32, i32),
}

impl std::ops::Deref for Laying {
    type Target = Genes;

    fn deref(&self) -> &Genes {
        &self.genes
    }
}

impl std::ops::DerefMut for Laying {
    fn deref_mut(&mut self) -> &mut Genes {
        &mut self.genes
    }
}

impl From<Genes> for Laying {
    /// A placement laid afresh: no rail added, no restriction, its pins among the avoided ports.
    fn from(mut genes: Genes) -> Laying {
        let avoided_ports = std::mem::take(&mut genes.pins)
            .into_iter()
            .map(|(edge, pins)| (edge, AvoidedPorts { source_pin: pins.source_pin, target_pin: pins.target_pin, ..AvoidedPorts::default() }))
            .collect();
        Laying {
            genes,
            extra_column_rails: Vec::new(),
            extra_row_rails: Vec::new(),
            avoided_sides: BTreeMap::new(),
            split_at_source: Vec::new(),
            fan_hub_sides: BTreeMap::new(),
            avoided_ports,
            routed_before: Vec::new(),
            trunk_offsets: BTreeMap::new(),
            changed_edges: Vec::new(),
            moved_ports: Vec::new(),
            shift: (0, 0),
        }
    }
}

impl Laying {
    /// Copy of the laying for a child: without the changed-relations list and the move description.
    pub fn child(&self) -> Laying {
        Laying {
            genes: Genes {
                operation: String::new(),
                cause: String::new(),
                picked: String::new(),
                path: String::new(),
                ..self.genes.clone()
            },
            changed_edges: Vec::new(),
            moved_ports: Vec::new(),
            shift: (0, 0),
            ..self.clone()
        }
    }

    /// The placement alone — the slots, the flow kinds, the split and the loose fans, the pins of ends —, every routing
    /// choice dropped: what a layout file keeps.
    pub fn placement(&self) -> Genes {
        Genes { origin: FIRST_ORIGIN, ..self.child().into_genes() }
    }

    /// The genes with the pins of the laying: its placement, every routing choice dropped, the rest kept.
    pub fn into_genes(self) -> Genes {
        let pins = self
            .avoided_ports
            .iter()
            .filter(|(_, ports)| ports.source_pin.is_some() || ports.target_pin.is_some())
            .map(|(&edge, ports)| (edge, PortPins { source_pin: ports.source_pin, target_pin: ports.target_pin }))
            .collect();
        Genes { pins, ..self.genes }
    }

    /// The placement laid afresh (`placement`): what a picture's routes are laid from (`lay::lay`).
    pub fn placement_only(&self) -> Laying {
        Laying::from(self.placement())
    }

    /// Rows and columns start at zero: leading empty rows and columns are removed,
    /// going negative shifts everything. Extra corridor rails shift with the slots.
    pub fn normalize(&mut self) {
        let (first_column, first_row) = self.genes.normalize();
        self.shift = (self.shift.0 + first_column, self.shift.1 + first_row);
        for (axis, first) in [(Axis::Down, first_row), (Axis::Right, first_column)] {
            if first != 0 {
                let rails = self.rails_mut(axis);
                *rails = shift_rails(rails, first);
            }
        }
    }

    /// The extra rails of the corridors before the lines along an axis.
    pub fn rails(&self, axis: Axis) -> &Vec<i32> {
        axis.pick(&self.extra_column_rails, &self.extra_row_rails)
    }

    pub fn rails_mut(&mut self, axis: Axis) -> &mut Vec<i32> {
        axis.pick(&mut self.extra_column_rails, &mut self.extra_row_rails)
    }

    pub fn total_extra_rails(&self) -> i32 {
        self.extra_column_rails.iter().sum::<i32>() + self.extra_row_rails.iter().sum::<i32>()
    }
}

/// The origin of a layout with no seed of its own: a layout file, a test.
const FIRST_ORIGIN: u32 = 1;

fn first_origin() -> u32 {
    FIRST_ORIGIN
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

/// Removes empty rows and columns: slots shift left and up.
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

    fn genes(row: Vec<i32>, column: Vec<i32>) -> Laying {
        Laying { extra_column_rails: vec![1, 2, 3], ..Laying::from(Genes::new(row, column)) }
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
