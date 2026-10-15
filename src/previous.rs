//! Previous layout as a search lineage. Genes of the old layout are carried onto the new spec: nodes and relations
//! are matched by name, removed ones disappear, new ones land next to their neighbours. The goal is a familiar
//! arrangement between redraws; the carried layout competes with random ones on equal terms.

use crate::fans::{block_cells_valid, is_block};
use crate::files::{LayoutFile, LayoutIds};
use crate::genes::{AvoidedSides, Genes};
use crate::graph::DiagramGraph;
use crate::mutations::remap_extra_rails;
use crate::placement::{placement_is_valid, placement_is_valid_among, squeeze_empty_lines};
use std::collections::{BTreeMap, HashMap};

/// Graph relation names: `from>to#n`, n is the index among relations of the same pair. Independent of spec relation ids.
pub fn edge_keys(graph: &DiagramGraph) -> Vec<String> {
    let mut seen: HashMap<(usize, usize), usize> = HashMap::new();
    graph
        .edges
        .iter()
        .map(|edge| {
            let count = seen.entry((edge.source, edge.target)).or_default();
            *count += 1;
            format!(
                "{}>{}#{}",
                graph.nodes[edge.source].id, graph.nodes[edge.target].id, *count
            )
        })
        .collect()
}

fn fan_key(edge_keys: &[String], graph: &DiagramGraph, fan: usize) -> Vec<String> {
    let mut key: Vec<String> = graph.fans[fan]
        .edges
        .iter()
        .map(|&edge| edge_keys[edge].clone())
        .collect();
    key.sort();
    key
}

/// Names for the layout file by the genes of this graph.
pub fn layout_ids(graph: &DiagramGraph, genes: &Genes) -> LayoutIds {
    let edges = edge_keys(graph);
    LayoutIds {
        nodes: graph.nodes[..graph.real_nodes].iter().map(|node| node.id.clone()).collect(),
        split_fans: genes
            .split_fans
            .iter()
            .map(|&fan| fan_key(&edges, graph, fan))
            .collect(),
        edges,
    }
}

/// Carry-over summary for the log.
pub struct Adapted {
    pub genes: Genes,
    pub kept: usize,
    pub added: usize,
    pub moved: usize,
    pub removed: usize,
}

impl Adapted {
    pub fn summary(&self) -> String {
        format!(
            "nodes kept in place {}, new {}, moved {}, removed {}",
            self.kept, self.added, self.moved, self.removed
        )
    }
}

/// Carries a previous layout onto the graph. None — carrying failed: names do not match the genes
/// or new nodes found no valid cells.
pub fn adapt_layout(
    graph: &DiagramGraph,
    previous: &LayoutFile,
    ids: &LayoutIds,
) -> Option<Adapted> {
    let old = &previous.genes;
    if ids.nodes.len() != old.row.len() || ids.nodes.is_empty() {
        return None;
    }
    let old_node: HashMap<&str, usize> = ids
        .nodes
        .iter()
        .enumerate()
        .map(|(index, id)| (id.as_str(), index))
        .collect();
    // The previous layout holds the nodes of its spec. A cell a kept node covers now stands under the old cell of
    // the node, so the rows a tall node covers are not squeezed away as empty.
    let count = graph.nodes.len();
    let real = graph.real_nodes;
    let matched: Vec<Option<usize>> = (0..count)
        .map(|node| old_node.get(graph.nodes[graph.owner_of(node)].id.as_str()).copied())
        .collect();
    let kept_nodes: Vec<usize> = (0..count).filter(|&node| matched[node].is_some()).collect();
    let kept_real = kept_nodes.iter().filter(|&&node| node < real).count();
    let removed = ids.nodes.len() - kept_real;

    // Cells of kept nodes without rows and columns of removed ones; extra rails move with their lines.
    let old_rows: Vec<i32> = kept_nodes
        .iter()
        .map(|&node| {
            let owner = graph.owner_of(node);
            let below = graph.covered_cells(owner).position(|cell| cell == node).map_or(0, |place| place as i32 + 1);
            old.row[matched[node].unwrap()] + below
        })
        .collect();
    let old_columns: Vec<i32> = kept_nodes
        .iter()
        .map(|&node| old.column[matched[node].unwrap()])
        .collect();
    let (new_rows, new_columns) = (
        squeeze_empty_lines(&old_rows),
        squeeze_empty_lines(&old_columns),
    );
    let mut genes = Genes {
        row: vec![0; count],
        column: vec![0; count],
        extra_column_rails: remap_extra_rails(&old.extra_column_rails, &old_columns, &new_columns),
        extra_row_rails: remap_extra_rails(&old.extra_row_rails, &old_rows, &new_rows),
        routing_order: old.routing_order,
        routing_seed: old.routing_seed,
        avoided_sides: BTreeMap::new(),
        split_fans: Vec::new(),
        flow_kinds: previous_flow_kinds(graph, old),
        split_at_source: Vec::new(),
        changed_edges: Vec::new(),
        operation: "previous".to_string(),
        cause: String::new(),
        picked: String::new(),
        path: String::new(),
        shift: (0, 0),
    };
    let keys = edge_keys(graph);
    let old_edge: HashMap<&str, usize> = ids
        .edges
        .iter()
        .enumerate()
        .map(|(index, key)| (key.as_str(), index))
        .collect();
    for (edge, key) in keys.iter().enumerate() {
        if let Some(sides) = old_edge
            .get(key.as_str())
            .and_then(|index| old.avoided_sides.get(index))
        {
            genes.avoided_sides.insert(edge, AvoidedSides::clone(sides));
        }
        if old_edge.get(key.as_str()).is_some_and(|index| old.split_at_source.contains(index)) {
            genes.split_at_source.push(edge);
        }
    }
    for fan in 0..graph.fans.len() {
        if ids.split_fans.contains(&fan_key(&keys, graph, fan)) {
            genes.split_fans.push(fan);
        }
    }

    // Kept nodes take their old cells one by one, a tall one with the cells it covers; one that does not fit is
    // placed anew, as a new node.
    let mut placed = vec![false; count];
    let mut pending: Vec<usize> = (0..real).filter(|&node| matched[node].is_none()).collect();
    let added = pending.len();
    let mut moved = 0;
    for (index, &node) in kept_nodes.iter().enumerate() {
        genes.row[node] = new_rows[index];
        genes.column[node] = new_columns[index];
    }
    for &node in kept_nodes.iter().filter(|&&node| node < real) {
        let cells = || std::iter::once(node).chain(graph.covered_cells(node));
        cells().for_each(|cell| placed[cell] = true);
        if !placement_is_valid_among(graph, &genes, &placed) {
            cells().for_each(|cell| placed[cell] = false);
            pending.push(node);
            moved += 1;
        }
    }

    // New nodes one by one, the one with more placed neighbours first.
    while !pending.is_empty() {
        let neighbours_placed = |node: usize| {
            neighbours(graph, node)
                .into_iter()
                .filter(|&other| placed[other])
                .count()
        };
        let pick = (0..pending.len())
            .max_by_key(|&index| (neighbours_placed(pending[index]), std::cmp::Reverse(index)))
            .expect("there are nodes");
        let node = pending.remove(pick);
        if !place_node(graph, &mut genes, &mut placed, node) {
            return None;
        }
    }

    // A fan block whose targets did not end up side by side is routed relation by relation: the search can rebuild it.
    for fan in 0..graph.fans.len() {
        if is_block(graph, &genes, fan) && !block_cells_valid(graph, &genes.row, &genes.column, fan)
        {
            genes.split_fans.push(fan);
        }
    }
    genes.split_fans.sort_unstable();
    genes.normalize();
    // The previous layout breaks flow order — repair; if repair fails, the layout is not carried over.
    if !placement_is_valid(graph, &genes) {
        genes = crate::flows::repair(graph, &genes, placement_is_valid)?;
    }
    Some(Adapted {
        genes,
        kept: kept_real - moved,
        added,
        moved,
        removed,
    })
}

/// Flow kinds of the previous layout if the flow count is the same; otherwise the spec kinds, `auto` as left-to-right.
fn previous_flow_kinds(graph: &DiagramGraph, old: &Genes) -> Vec<crate::flows::FlowKind> {
    use crate::flows::FlowKind;
    graph
        .flows
        .iter()
        .enumerate()
        .map(|(index, flow)| match flow.kind {
            FlowKind::Auto => old
                .flow_kinds
                .get(index)
                .copied()
                .filter(|kind| old.flow_kinds.len() == graph.flows.len() && *kind != FlowKind::Auto)
                .unwrap_or(FlowKind::LeftToRight),
            kind => kind,
        })
        .collect()
}

fn neighbours(graph: &DiagramGraph, node: usize) -> Vec<usize> {
    graph.outgoing_edges[node]
        .iter()
        .map(|&edge| graph.edges[edge].target)
        .chain(
            graph.incoming_edges[node]
                .iter()
                .map(|&edge| graph.edges[edge].source),
        )
        .collect()
}

/// Cell a node is drawn to: the middle of placed neighbours, else the middle of placed nodes of the
/// nearest container, else right of everything.
fn target_cell(graph: &DiagramGraph, genes: &Genes, placed: &[bool], node: usize) -> (i32, i32) {
    let mean = |nodes: &[usize]| -> Option<(i32, i32)> {
        let nodes: Vec<usize> = nodes
            .iter()
            .copied()
            .filter(|&other| placed[other])
            .collect();
        if nodes.is_empty() {
            return None;
        }
        let count = nodes.len() as f64;
        let row = nodes
            .iter()
            .map(|&other| genes.row[other] as f64)
            .sum::<f64>()
            / count;
        let column = nodes
            .iter()
            .map(|&other| genes.column[other] as f64)
            .sum::<f64>()
            / count;
        Some((row.round() as i32, column.round() as i32))
    };
    if let Some(cell) = mean(&neighbours(graph, node)) {
        return cell;
    }
    for &container in &graph.nodes[node].container_chain {
        if let Some(cell) = mean(&graph.containers[container].all_nodes) {
            return cell;
        }
    }
    let last_column = (0..graph.nodes.len())
        .filter(|&other| placed[other])
        .map(|other| genes.column[other])
        .max()
        .unwrap_or(-1);
    (0, last_column + 1)
}

enum Spot {
    Cell(i32, i32),
    /// Insert an empty column with this index and stand in it at the row.
    NewColumn(i32, i32),
    /// Insert an empty row with this index and stand in it at the column.
    NewRow(i32, i32),
}

/// Puts a node into the nearest valid cell: a free neighbour, then inserting a row or column
/// at the target (relative order of the rest is kept), then free cells further away. A tall node goes with the
/// cells it covers: a place where they do not fit, or a line inserted through another tall node, is not valid.
fn place_node(graph: &DiagramGraph, genes: &mut Genes, placed: &mut [bool], node: usize) -> bool {
    let (target_row, target_column) = target_cell(graph, genes, placed, node);
    let placed_nodes: Vec<usize> = (0..graph.nodes.len())
        .filter(|&other| placed[other])
        .collect();
    let extent = placed_nodes
        .iter()
        .map(|&other| genes.row[other].max(genes.column[other]))
        .max()
        .unwrap_or(0)
        + 2;
    let occupied = |row: i32, column: i32| {
        placed_nodes
            .iter()
            .any(|&other| genes.row[other] == row && genes.column[other] == column)
    };
    let mut spots: Vec<(f64, Spot)> = Vec::new();
    for distance in 0..=extent * 2 {
        for row_delta in -distance..=distance {
            let column_delta_abs = distance - row_delta.abs();
            for column_delta in [column_delta_abs, -column_delta_abs] {
                let (row, column) = (target_row + row_delta, target_column + column_delta);
                if row >= 0 && column >= 0 && !occupied(row, column) {
                    spots.push((distance as f64, Spot::Cell(row, column)));
                }
                if column_delta_abs == 0 {
                    break;
                }
            }
        }
    }
    let row = target_row.max(0);
    let column = target_column.max(0);
    spots.push((1.5, Spot::NewColumn(column, row)));
    spots.push((1.6, Spot::NewColumn(column + 1, row)));
    spots.push((1.7, Spot::NewRow(row, column)));
    spots.push((1.8, Spot::NewRow(row + 1, column)));
    spots.push((f64::MAX, Spot::NewColumn(extent + 1, row)));
    spots.push((f64::MAX, Spot::NewRow(extent + 1, column)));
    spots.sort_by(|first, second| first.0.total_cmp(&second.0));
    placed[node] = true;
    graph.covered_cells(node).for_each(|cell| placed[cell] = true);
    for (_, spot) in spots {
        let mut trial = genes.clone();
        let (row, column) = match spot {
            Spot::Cell(row, column) => (row, column),
            Spot::NewColumn(at, row) => {
                insert_line(
                    &mut trial.column,
                    &mut trial.extra_column_rails,
                    placed,
                    node,
                    at,
                );
                (row, at)
            }
            Spot::NewRow(at, column) => {
                insert_line(&mut trial.row, &mut trial.extra_row_rails, placed, node, at);
                (at, column)
            }
        };
        trial.row[node] = row;
        trial.column[node] = column;
        for (below, cell) in graph.covered_cells(node).enumerate() {
            trial.row[cell] = row + below as i32 + 1;
            trial.column[cell] = column;
        }
        if placement_is_valid_among(graph, &trial, placed) {
            *genes = trial;
            return true;
        }
    }
    placed[node] = false;
    graph.covered_cells(node).for_each(|cell| placed[cell] = false);
    false
}

/// Empty line at index `at`: placed nodes on this line and beyond shift by one.
fn insert_line(
    values: &mut [i32],
    extra_rails: &mut Vec<i32>,
    placed: &[bool],
    node: usize,
    at: i32,
) {
    for (other, value) in values.iter_mut().enumerate() {
        if placed[other] && other != node && *value >= at {
            *value += 1;
        }
    }
    if (at as usize) < extra_rails.len() {
        extra_rails.insert(at as usize, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{LAYOUT_FORMAT_VERSION, ScoreRecord};
    use crate::placement::initial_placement;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    fn graph(json: &str) -> DiagramGraph {
        DiagramGraph::from_spec(&spec_from_json(json)).unwrap()
    }

    fn layout_of(graph: &DiagramGraph, genes: &Genes) -> LayoutFile {
        LayoutFile {
            format_version: LAYOUT_FORMAT_VERSION,
            engine_version: String::new(),
            spec_hash: String::new(),
            source_version: None,
            random_seed: 1,
            score: ScoreRecord {
                total: 0.0,
                parts: Default::default(),
            },
            stats: None,
            genes: graph.stored_genes(genes),
            routing: None,
            ids: Some(layout_ids(graph, genes)),
        }
    }

    const OLD: &str = r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}],
        "containers":[{"id":"box","contains":["b","c"]}],"fans":[{"id":"f"}],
        "relations":[{"from":"a","to":"b","role":"main"},{"from":"b","to":"c","role":"main"},
                     {"from":"c","to":"d","fan":"f"},{"from":"c","to":"e","fan":"f"}]}"#;

    #[test]
    fn same_spec_keeps_every_cell() {
        let old = graph(OLD);
        let settings = Settings::for_tests();
        for seed in 0..30 {
            let genes = initial_placement(&old, seed, &settings.placement);
            let adapted =
                adapt_layout(&old, &layout_of(&old, &genes), &layout_ids(&old, &genes)).unwrap();
            let mut expected = genes.clone();
            expected.normalize();
            assert_eq!(
                adapted.genes.composition(),
                expected.composition(),
                "seed {seed}"
            );
            assert_eq!((adapted.added, adapted.moved, adapted.removed), (0, 0, 0));
        }
    }

    #[test]
    fn removed_and_added_nodes_keep_the_rest_in_order() {
        let old = graph(OLD);
        // Node d is gone; new ones are x in a container next to c and y linked to a.
        let new = graph(
            r#"{"nodes":[{"id":"y","name":"Y"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"e","name":"E"},{"id":"x","name":"X"}],
            "containers":[{"id":"box","contains":["b","c","x"]}],
            "relations":[{"from":"a","to":"b","role":"main"},{"from":"b","to":"c","role":"main"},
                         {"from":"c","to":"e"},{"from":"c","to":"x"},{"from":"y","to":"a"}]}"#,
        );
        let settings = Settings::for_tests();
        for seed in 0..30 {
            let genes = initial_placement(&old, seed, &settings.placement);
            let adapted = adapt_layout(&new, &layout_of(&old, &genes), &layout_ids(&old, &genes))
                .unwrap_or_else(|| panic!("seed {seed}: carry-over failed"));
            assert!(placement_is_valid(&new, &adapted.genes));
            assert_eq!((adapted.added, adapted.removed), (2, 1));
            // Kept nodes keep their relative order by rows and columns.
            let kept = [("a", 0), ("b", 1), ("c", 2), ("e", 4)];
            for &(first, old_first) in &kept {
                for &(second, old_second) in &kept {
                    let new_index =
                        |id: &str| new.nodes.iter().position(|node| node.id == id).unwrap();
                    let (f, s) = (new_index(first), new_index(second));
                    assert_eq!(
                        genes.row[old_first].cmp(&genes.row[old_second]),
                        adapted.genes.row[f].cmp(&adapted.genes.row[s]),
                        "seed {seed}: rows {first} and {second}"
                    );
                    assert_eq!(
                        genes.column[old_first].cmp(&genes.column[old_second]),
                        adapted.genes.column[f].cmp(&adapted.genes.column[s]),
                        "seed {seed}: columns {first} and {second}"
                    );
                }
            }
        }
    }

    /// A layout with tall nodes is carried over with the cells they cover: onto its own spec — as it stands, onto
    /// a spec where a node grew taller — as a valid placement.
    #[test]
    fn carries_tall_nodes_over() {
        let spec = spec_from_json(OLD);
        let old = DiagramGraph::with_spans(&spec, &[1, 3, 1, 2, 1]).unwrap();
        let taller = DiagramGraph::with_spans(&spec, &[2, 3, 4, 2, 1]).unwrap();
        let settings = Settings::for_tests();
        for seed in 0..30 {
            let mut genes = initial_placement(&old, seed, &settings.placement);
            genes.normalize();
            let layout = layout_of(&old, &genes);
            assert_eq!(layout.genes.row.len(), 5);
            let same = adapt_layout(&old, &layout, &layout_ids(&old, &genes)).expect("carry-over");
            assert_eq!((same.kept, same.moved, same.added, same.removed), (5, 0, 0, 0), "seed {seed}");
            assert_eq!(genes.composition(), same.genes.composition(), "seed {seed}");
            assert!(placement_is_valid(&old, &same.genes));
            let grown = adapt_layout(&taller, &layout, &layout_ids(&old, &genes)).expect("carry-over");
            assert!(placement_is_valid(&taller, &grown.genes), "seed {seed}");
            assert_eq!(grown.kept + grown.moved, 5);
        }
    }
}
