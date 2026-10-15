//! Layout genes: what the search changes. Node cells, extra corridor rails, routing order and
//! seed, forbidden port sides, split fans, relations split at their source. Everything else is computed from the genes.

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

/// Port sides a relation avoids: 0 right, 1 bottom, 2 left, 3 top.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvoidedSides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outgoing: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incoming: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Genes {
    /// Cell row of each node: the top cell of a tall one. After the nodes come the cells tall nodes cover, each
    /// under its node; a layout file keeps the nodes only.
    pub row: Vec<i32>,
    /// Cell column of each node and, after the nodes, of each covered cell.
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
    /// Kind of each flow in this layout: for `auto`, the one chosen by the search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flow_kinds: Vec<crate::flows::FlowKind>,
    /// Relations whose first turn takes the rail nearer to the source, sorted: see `routing.split_at_source`. The
    /// routing decides the set; the layout that is kept takes it from its evaluation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub split_at_source: Vec<usize>,
    /// Relations whose routes the child routes anew; the rest are taken from the parent.
    #[serde(skip)]
    pub changed_edges: Vec<usize>,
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
    /// Columns and rows normalize removed before the cells since the copy from the parent: the parent's routes move
    /// by the same amount.
    #[serde(skip)]
    pub shift: (i32, i32),
}

impl Genes {
    /// Copy of the genes for a child: without the changed-relations list and the move description.
    pub fn child(&self) -> Genes {
        Genes {
            changed_edges: Vec::new(),
            operation: String::new(),
            cause: String::new(),
            picked: String::new(),
            path: String::new(),
            shift: (0, 0),
            ..self.clone()
        }
    }

    /// Rows and columns start at zero: leading empty rows and columns are removed,
    /// going negative shifts everything. Extra corridor rails shift with the cells.
    pub fn normalize(&mut self) {
        let first_row = *self.row.iter().min().expect("there are nodes");
        let first_column = *self.column.iter().min().expect("there are nodes");
        self.shift = (self.shift.0 + first_column, self.shift.1 + first_row);
        if first_row != 0 {
            for row in &mut self.row {
                *row -= first_row;
            }
            self.extra_row_rails = shift_rails(&self.extra_row_rails, first_row);
        }
        if first_column != 0 {
            for column in &mut self.column {
                *column -= first_column;
            }
            self.extra_column_rails = shift_rails(&self.extra_column_rails, first_column);
        }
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

    /// Node in a cell, or None.
    pub fn node_at(&self, row: i32, column: i32) -> Option<usize> {
        (0..self.row.len()).find(|&node| self.row[node] == row && self.column[node] == column)
    }

    pub fn is_fan_split(&self, fan: usize) -> bool {
        self.split_fans.contains(&fan)
    }

    pub fn total_extra_rails(&self) -> i32 {
        self.extra_column_rails.iter().sum::<i32>() + self.extra_row_rails.iter().sum::<i32>()
    }
}

/// Shift of the extra rail list when cells shift by `shift`: a negative first index adds empty corridors at the start.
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
        Genes {
            row,
            column,
            extra_column_rails: vec![1, 2, 3],
            extra_row_rails: vec![],
            routing_order: RoutingOrder::PrimaryFirst,
            routing_seed: 1,
            avoided_sides: BTreeMap::new(),
            split_fans: vec![],
            flow_kinds: vec![],
            split_at_source: vec![],
            changed_edges: vec![],
            operation: String::new(),
            cause: String::new(),
            picked: String::new(),
            path: String::new(),
            shift: (0, 0),
        }
    }

    #[test]
    fn normalize_moves_cells_and_rails_to_zero() {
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
    fn split_at_source_is_optional_in_a_layout_file() {
        let plain = genes(vec![0, 1], vec![0, 0]);
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("split_at_source"));
        let read: Genes = serde_json::from_str(&text).unwrap();
        assert!(read.split_at_source.is_empty());
        let split = Genes { split_at_source: vec![0, 2], ..plain };
        let read: Genes = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
        assert_eq!(read.split_at_source, vec![0, 2]);
    }

    #[test]
    fn composition_ignores_gaps() {
        assert_eq!(
            genes(vec![0, 5], vec![0, 0]).composition(),
            genes(vec![0, 1], vec![3, 3]).composition()
        );
    }
}
