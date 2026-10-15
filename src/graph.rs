//! Diagram graph before layout: nodes, relations, container tree, strongly connected components, flow layers, fans.
//! Reads a validated spec and yields the indexes all layout stages use.

use crate::spec::DiagramSpec;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub id: String,
    /// Direct container of the node.
    pub container: Option<usize>,
    /// Containers of the node from inner to outer.
    pub container_chain: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct GraphEdge {
    pub id: String,
    pub source: usize,
    pub target: usize,
    pub label: Option<String>,
    /// Relation technology: the bottom line of the label.
    pub technology: Option<String>,
    pub primary: bool,
    pub fan: Option<usize>,
    /// Line group, from 1: relations of one fan share a group, other relations each have their own.
    pub group: u32,
}

impl GraphEdge {
    /// The relation has a label: text or technology.
    pub fn has_label(&self) -> bool {
        self.label.is_some() || self.technology.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct GraphContainer {
    pub id: String,
    pub label: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub direct_nodes: Vec<usize>,
    /// All nodes inside, including nested containers.
    pub all_nodes: Vec<usize>,
    /// Nesting height: 1 — no containers inside.
    pub nesting_height: usize,
    /// Frame line: dashed by default.
    pub line: crate::spec::LineStyle,
    /// The container has a type: its title starts with the type icon and is wider by it.
    pub typed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanDirection {
    /// Shared source: relations fan out from a shared node.
    Outgoing,
    /// Shared target: relations converge into a shared node.
    Incoming,
}

#[derive(Debug, Clone)]
pub struct Fan {
    pub id: String,
    pub label: Option<String>,
    /// Fan technology: the bottom line of the shared label.
    pub technology: Option<String>,
    pub edges: Vec<usize>,
    pub direction: FanDirection,
    pub common_node: usize,
    /// The other end of each fan relation, in relation order.
    pub member_nodes: Vec<usize>,
    /// Distinct fan members.
    pub members: Vec<usize>,
    /// The fan may be a block: targets differ, the shared node is not a target, targets share a container and no other block.
    pub blockable: bool,
}

#[derive(Debug, Clone)]
pub struct DiagramGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub containers: Vec<GraphContainer>,
    pub fans: Vec<Fan>,
    pub outgoing_edges: Vec<Vec<usize>>,
    pub incoming_edges: Vec<Vec<usize>>,
    /// Strongly connected component of the node over flow relations.
    pub component_of_node: Vec<usize>,
    pub component_sizes: Vec<usize>,
    /// Left-to-right flow layer: main relations, or all relations if there are none.
    pub flow_layer: Vec<i32>,
    pub has_primary_edges: bool,
    /// Spec flows: ordered chains of nodes and containers.
    pub flows: Vec<crate::flows::Flow>,
    /// Rigid groups of the strict flows `column` and `row`: nodes with fixed relative cells.
    pub rigid_groups: Vec<crate::flows::RigidGroup>,
    /// Rigid group of each node, if it stands in a strict flow.
    pub rigid_of_node: Vec<Option<usize>>,
    /// Relations of one node with several items of one strict flow: they keep one side of the items.
    pub strict_fans: Vec<crate::flows::StrictFan>,
    /// Strict fan of each relation, if it stands in one.
    pub strict_fan_of_edge: Vec<Option<usize>>,
    /// Temporary fan candidates: relations of one node in one direction outside fans whose other ends may stand
    /// as a block. Only the initial placement uses them; routing and score do not see them.
    pub free_fans: Vec<Fan>,
    /// Nodes of the spec. The nodes after them are covered cells: a node that is `k` cells tall is followed by
    /// `k − 1` of them, standing right under it one by one. A covered cell has the container of its node and no
    /// relations; the layout keeps it under its node as a rigid group, so no other node takes the cell. Only the
    /// search sees covered cells: the grid, the routes and the picture work with the nodes of the spec.
    pub real_nodes: usize,
    /// Covered cells of each node of the spec, as node indexes: empty for a node of one cell.
    covered: Vec<std::ops::Range<usize>>,
    /// Rigid groups of the strict flows: the first ones of `rigid_groups`. The rest hold a tall node each.
    pub strict_groups: usize,
}

impl DiagramGraph {
    /// The graph of a spec where every node takes one cell.
    #[cfg(test)]
    pub fn from_spec(spec: &DiagramSpec) -> Result<DiagramGraph, String> {
        DiagramGraph::with_spans(spec, &[])
    }

    /// The graph of a spec whose nodes take `spans` cells of height each, in spec order; a missing span is 1.
    pub fn with_spans(spec: &DiagramSpec, spans: &[i32]) -> Result<DiagramGraph, String> {
        let node_index: HashMap<&str, usize> = spec
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let container_index: HashMap<&str, usize> = spec
            .containers
            .iter()
            .enumerate()
            .map(|(index, container)| (container.id.as_str(), index))
            .collect();
        let parent_of = spec.parent_container_of();

        let mut containers: Vec<GraphContainer> = spec
            .containers
            .iter()
            .map(|container| GraphContainer {
                id: container.id.clone(),
                label: container
                    .label
                    .clone()
                    .unwrap_or_else(|| container.id.clone()),
                parent: parent_of
                    .get(&container.id)
                    .map(|parent| container_index[parent.as_str()]),
                children: Vec::new(),
                direct_nodes: Vec::new(),
                all_nodes: Vec::new(),
                nesting_height: 1,
                line: container.line.unwrap_or(crate::spec::LineStyle::Dashed),
                typed: container.container_type.is_some(),
            })
            .collect();
        for index in 0..containers.len() {
            if let Some(parent) = containers[index].parent {
                containers[parent].children.push(index);
            }
        }
        let mut nodes: Vec<GraphNode> = spec
            .nodes
            .iter()
            .map(|node| GraphNode {
                id: node.id.clone(),
                container: parent_of
                    .get(&node.id)
                    .map(|parent| container_index[parent.as_str()]),
                container_chain: Vec::new(),
            })
            .collect();
        // Covered cells follow the nodes of the spec: each is a node with the name and the container of its owner.
        let real_nodes = nodes.len();
        let mut covered = Vec::with_capacity(real_nodes);
        for owner in 0..real_nodes {
            let first = nodes.len();
            for _ in 1..spans.get(owner).copied().unwrap_or(1) {
                nodes.push(nodes[owner].clone());
            }
            covered.push(first..nodes.len());
        }
        let tall = |node: usize| covered.get(node).is_some_and(|cells| !cells.is_empty());
        for (index, node) in nodes.iter().enumerate() {
            if let Some(container) = node.container {
                containers[container].direct_nodes.push(index);
            }
        }
        let roots: Vec<usize> = (0..containers.len())
            .filter(|&index| containers[index].parent.is_none())
            .collect();
        let mut visited = vec![false; containers.len()];
        for root in roots {
            fill_container_contents(&mut containers, root, &mut visited, &mut HashSet::new())?;
        }
        if visited.iter().any(|&seen| !seen) {
            return Err("containers are nested in a cycle".into());
        }
        if let Some(empty) = containers
            .iter()
            .find(|container| container.all_nodes.is_empty())
        {
            return Err(format!("container {} is empty", empty.id));
        }
        for node in &mut nodes {
            let mut chain = Vec::new();
            let mut current = node.container;
            while let Some(container) = current {
                chain.push(container);
                current = containers[container].parent;
            }
            node.container_chain = chain;
        }

        let mut edges: Vec<GraphEdge> = spec
            .relations
            .iter()
            .enumerate()
            .map(|(index, relation)| GraphEdge {
                id: spec.relation_id(index),
                source: node_index[relation.from.as_str()],
                target: node_index[relation.to.as_str()],
                label: relation
                    .label
                    .clone()
                    .filter(|label| !label.trim().is_empty()),
                technology: relation
                    .technology
                    .clone()
                    .filter(|technology| !technology.trim().is_empty()),
                primary: relation.is_primary(),
                fan: None,
                group: 0,
            })
            .collect();
        let node_count = nodes.len();
        let mut outgoing_edges = vec![Vec::new(); node_count];
        let mut incoming_edges = vec![Vec::new(); node_count];
        for (index, edge) in edges.iter().enumerate() {
            outgoing_edges[edge.source].push(index);
            incoming_edges[edge.target].push(index);
        }

        let has_primary_edges = edges.iter().any(|edge| edge.primary);
        let flow_edges: Vec<(usize, usize)> = edges
            .iter()
            .filter(|edge| edge.primary || !has_primary_edges)
            .map(|edge| (edge.source, edge.target))
            .collect();
        let components = strongly_connected_components(node_count, &flow_edges);
        let (dag_layer, in_flow) = dag_layers(node_count, &flow_edges, &components);
        let all_edge_ends: Vec<(usize, usize)> = edges
            .iter()
            .map(|edge| (edge.source, edge.target))
            .collect();
        let mut flow_layer = fill_layers_outside_flow(node_count, &all_edge_ends, dag_layer, in_flow);
        for (owner, cells) in covered.iter().enumerate() {
            for cell in cells.clone() {
                flow_layer[cell] = flow_layer[owner];
            }
        }

        let mut fans = build_fans(spec, &nodes, &mut edges)?;
        // A fan block stands in neighbouring cells of one line: a fan with a tall target is never a block.
        for fan in &mut fans {
            if fan.members.iter().any(|&member| tall(member)) {
                fan.blockable = false;
            }
        }
        // A strict flow outranks a fan: a fan with a target in a rigid group is never a block.
        let strict_items: HashSet<&str> = spec
            .flows
            .iter()
            .filter(|flow| crate::flows::FlowKind::parse(&flow.kind).is_some_and(|kind| kind.is_strict()))
            .flat_map(|flow| flow.items.iter().map(String::as_str))
            .collect();
        if !strict_items.is_empty() {
            for fan in &mut fans {
                if fan.members.iter().any(|&member| strict_items.contains(nodes[member].id.as_str())) {
                    fan.blockable = false;
                }
            }
        }
        let mut free_fans = free_fans(&nodes, &edges, &outgoing_edges, &incoming_edges, &fans);
        free_fans.retain(|fan| !fan.members.iter().any(|&member| tall(member)));
        let mut group_of_fan: HashMap<usize, u32> = HashMap::new();
        let mut group_count = 0;
        for edge in &mut edges {
            edge.group = match edge.fan {
                Some(fan) => *group_of_fan.entry(fan).or_insert_with(|| {
                    group_count += 1;
                    group_count
                }),
                None => {
                    group_count += 1;
                    group_count
                }
            };
        }
        let mut component_sizes = vec![0; components.iter().max().map_or(0, |max| max + 1)];
        for &component in &components {
            component_sizes[component] += 1;
        }
        let mut rigid_of_node = vec![None; node_count];
        let mut rigid_groups: Vec<crate::flows::RigidGroup> = crate::flows::unfold_strict(&spec.flows)?
            .into_iter()
            .enumerate()
            .map(|(index, group)| {
                let mut group_nodes: Vec<usize> =
                    group.cells.iter().map(|(item, _, _)| node_index[item.as_str()]).collect();
                let mut cells: Vec<(i32, i32)> = group.cells.iter().map(|&(_, row, column)| (row, column)).collect();
                if group_nodes.iter().any(|&node| tall(node)) {
                    // A row of the group is as high as its tallest node: the rows below step down past it, and
                    // every tall node takes its covered cells along.
                    let rows = cells.iter().map(|cell| cell.0).max().unwrap_or(0) + 1;
                    let mut top = vec![0; rows as usize + 1];
                    for row in 0..rows {
                        let height = (0..cells.len())
                            .filter(|&place| cells[place].0 == row)
                            .map(|place| covered[group_nodes[place]].len() as i32 + 1)
                            .max()
                            .unwrap_or(1);
                        top[row as usize + 1] = top[row as usize] + height;
                    }
                    for place in 0..cells.len() {
                        cells[place].0 = top[cells[place].0 as usize];
                        for (below, cell) in covered[group_nodes[place]].clone().enumerate() {
                            group_nodes.push(cell);
                            cells.push((cells[place].0 + below as i32 + 1, cells[place].1));
                        }
                    }
                }
                for &node in &group_nodes {
                    rigid_of_node[node] = Some(index);
                }
                crate::flows::RigidGroup {
                    height: cells.iter().map(|cell| cell.0).max().unwrap_or(0) + 1,
                    width: cells.iter().map(|cell| cell.1).max().unwrap_or(0) + 1,
                    nodes: group_nodes,
                    cells,
                }
            })
            .collect();
        // A tall node outside the strict flows is a rigid column of its own: the node and its covered cells.
        let strict_groups = rigid_groups.len();
        for (owner, cells) in covered.iter().enumerate() {
            if cells.is_empty() || rigid_of_node[owner].is_some() {
                continue;
            }
            let group_nodes: Vec<usize> = std::iter::once(owner).chain(cells.clone()).collect();
            for &node in &group_nodes {
                rigid_of_node[node] = Some(rigid_groups.len());
            }
            rigid_groups.push(crate::flows::RigidGroup {
                cells: (0..group_nodes.len() as i32).map(|row| (row, 0)).collect(),
                height: group_nodes.len() as i32,
                width: 1,
                nodes: group_nodes,
            });
        }
        let flows: Vec<crate::flows::Flow> = spec
            .flows
            .iter()
            .map(|flow| {
                let kind = crate::flows::FlowKind::parse(&flow.kind).expect("kind is validated");
                let items: Vec<crate::flows::FlowItem> = flow
                    .items
                    .iter()
                    .map(|item| match node_index.get(item.as_str()) {
                        Some(&node) => crate::flows::FlowItem::Node(node),
                        None => crate::flows::FlowItem::Container(container_index[item.as_str()]),
                    })
                    .collect();
                // The line of a strict flow, read from the cells of its rigid group.
                let along: Vec<i32> = if kind.is_strict() {
                    items
                        .iter()
                        .filter_map(|item| match *item {
                            crate::flows::FlowItem::Node(node) => rigid_of_node[node].map(|group| {
                                let group: &crate::flows::RigidGroup = &rigid_groups[group];
                                let place = group.nodes.iter().position(|&other| other == node).expect("node of the group");
                                if kind == crate::flows::FlowKind::Column { group.cells[place].0 } else { group.cells[place].1 }
                            }),
                            crate::flows::FlowItem::Container(_) => None,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                crate::flows::Flow {
                    id: flow.id.clone(),
                    kind,
                    offsets: along.iter().map(|cell| cell - along[0]).collect(),
                    items,
                    same_size: flow.same_size,
                }
            })
            .collect();
        // Strict fans: the relations of one node with two or more items of one strict flow. A relation joins the
        // first such flow in spec order.
        let mut strict_fans: Vec<crate::flows::StrictFan> = Vec::new();
        let mut strict_fan_of_edge: Vec<Option<usize>> = vec![None; edges.len()];
        for (flow_index, flow) in flows.iter().enumerate() {
            if !flow.kind.is_strict() {
                continue;
            }
            let on_line = |node: usize| flow.items.contains(&crate::flows::FlowItem::Node(node));
            for node in 0..node_count {
                let fan_edges: Vec<usize> = (0..edges.len())
                    .filter(|&edge| strict_fan_of_edge[edge].is_none())
                    .filter(|&edge| {
                        let (source, target) = (edges[edge].source, edges[edge].target);
                        (source == node && target != node && on_line(target)) || (target == node && source != node && on_line(source))
                    })
                    .collect();
                if fan_edges.len() < 2 {
                    continue;
                }
                for &edge in &fan_edges {
                    strict_fan_of_edge[edge] = Some(strict_fans.len());
                }
                strict_fans.push(crate::flows::StrictFan { node, flow: flow_index, edges: fan_edges });
            }
        }
        Ok(DiagramGraph {
            strict_fans,
            strict_fan_of_edge,
            flows,
            rigid_groups,
            rigid_of_node,
            nodes,
            edges,
            containers,
            fans,
            outgoing_edges,
            incoming_edges,
            component_of_node: components,
            component_sizes,
            flow_layer,
            has_primary_edges,
            free_fans,
            real_nodes,
            covered,
            strict_groups,
        })
    }

    /// Covered cells of a node, as node indexes, from the one right under it down: empty for a node of one cell
    /// and for a covered cell.
    pub fn covered_cells(&self, node: usize) -> std::ops::Range<usize> {
        self.covered.get(node).cloned().unwrap_or(0..0)
    }

    /// Cells of height a node takes; a covered cell is one cell.
    pub fn span_of(&self, node: usize) -> i32 {
        self.covered_cells(node).len() as i32 + 1
    }

    /// Rows from one node to another by the rows they cover. 0 — the nodes stand level: the middle row of one, the
    /// row of its side ports, lies among the rows of the other. Otherwise positive — `to` is below `from`, negative
    /// — above: the rows between the nearest rows of the two, and 1 for nodes that share only rows off their
    /// middles. For nodes of one cell it is the difference of their rows.
    pub fn rows_apart(&self, row: &[i32], from: usize, to: usize) -> i32 {
        let (from_span, to_span) = (self.span_of(from), self.span_of(to));
        let (from_last, to_last) = (row[from] + from_span - 1, row[to] + to_span - 1);
        let (from_middle, to_middle) = (row[from] + (from_span - 1) / 2, row[to] + (to_span - 1) / 2);
        if (row[to]..=to_last).contains(&from_middle) || (row[from]..=from_last).contains(&to_middle) {
            0
        } else if row[to] > from_last {
            row[to] - from_last
        } else if to_last < row[from] {
            to_last - row[from]
        } else {
            (to_middle - from_middle).signum()
        }
    }

    /// The node a covered cell belongs to; a node of the spec is its own.
    pub fn owner_of(&self, node: usize) -> usize {
        if node < self.real_nodes {
            return node;
        }
        (0..self.real_nodes).find(|&owner| self.covered[owner].contains(&node)).expect("a covered cell has a node")
    }

    /// Puts every covered cell under its node. Genes read from a layout file hold the cells of the nodes of the
    /// spec only: the covered cells are rebuilt here.
    pub fn restore_covered(&self, genes: &mut crate::genes::Genes) {
        genes.row.resize(self.nodes.len(), 0);
        genes.column.resize(self.nodes.len(), 0);
        for owner in 0..self.real_nodes {
            for (below, cell) in self.covered[owner].clone().enumerate() {
                genes.row[cell] = genes.row[owner] + below as i32 + 1;
                genes.column[cell] = genes.column[owner];
            }
        }
    }

    /// Every placed covered cell stands under its node, one by one.
    pub fn covered_hold(&self, genes: &crate::genes::Genes, placed: &[bool]) -> bool {
        (0..self.real_nodes).all(|owner| {
            self.covered[owner].clone().enumerate().all(|(below, cell)| {
                !placed[cell]
                    || (placed[owner]
                        && genes.row[cell] == genes.row[owner] + below as i32 + 1
                        && genes.column[cell] == genes.column[owner])
            })
        })
    }

    /// The genes as a layout file keeps them: the cells of the nodes of the spec, without the covered ones.
    pub fn stored_genes(&self, genes: &crate::genes::Genes) -> crate::genes::Genes {
        let mut stored = genes.clone();
        stored.row.truncate(self.real_nodes);
        stored.column.truncate(self.real_nodes);
        stored
    }

    /// Strict fans of one direction only: the relations that leave one node for two or more items of a strict flow,
    /// or enter it from two or more. A relation in and a relation out are a chain through the node, not a fan: they
    /// keep no side and are routed like any relation.
    pub fn keep_one_way_strict_fans(&mut self) {
        let mut strict_fans: Vec<crate::flows::StrictFan> = Vec::new();
        let mut strict_fan_of_edge: Vec<Option<usize>> = vec![None; self.edges.len()];
        for (flow_index, flow) in self.flows.iter().enumerate() {
            if !flow.kind.is_strict() {
                continue;
            }
            let on_line = |node: usize| flow.items.contains(&crate::flows::FlowItem::Node(node));
            for node in 0..self.nodes.len() {
                for outgoing in [true, false] {
                    let fan_edges: Vec<usize> = (0..self.edges.len())
                        .filter(|&edge| strict_fan_of_edge[edge].is_none())
                        .filter(|&edge| {
                            let (source, target) = (self.edges[edge].source, self.edges[edge].target);
                            if outgoing {
                                source == node && target != node && on_line(target)
                            } else {
                                target == node && source != node && on_line(source)
                            }
                        })
                        .collect();
                    if fan_edges.len() < 2 {
                        continue;
                    }
                    for &edge in &fan_edges {
                        strict_fan_of_edge[edge] = Some(strict_fans.len());
                    }
                    strict_fans.push(crate::flows::StrictFan { node, flow: flow_index, edges: fan_edges });
                }
            }
        }
        self.strict_fans = strict_fans;
        self.strict_fan_of_edge = strict_fan_of_edge;
    }

    /// The relations of every strict fan become one group of lines: they share a trunk and fork from it, as the
    /// relations of a fan do.
    pub fn join_strict_fans(&mut self) {
        for fan in &self.strict_fans {
            let group = self.edges[fan.edges[0]].group;
            let joined: Vec<u32> = fan.edges.iter().map(|&edge| self.edges[edge].group).collect();
            for edge in &mut self.edges {
                if joined.contains(&edge.group) {
                    edge.group = group;
                }
            }
        }
    }

    /// Two relations join the same pair of nodes, in either direction.
    pub fn same_node_pair(&self, first: usize, second: usize) -> bool {
        let (a, b) = (&self.edges[first], &self.edges[second]);
        (a.source == b.source && a.target == b.target) || (a.source == b.target && a.target == b.source)
    }

    /// Relations touching the nodes.
    pub fn edges_touching(&self, nodes: &[usize]) -> Vec<usize> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for &node in nodes {
            for &edge in self.outgoing_edges[node]
                .iter()
                .chain(&self.incoming_edges[node])
            {
                if seen.insert(edge) {
                    out.push(edge);
                }
            }
        }
        out
    }

    /// Relation inside a strongly connected component of several nodes (a cycle).
    pub fn edge_inside_cycle(&self, edge: usize) -> bool {
        let edge = &self.edges[edge];
        let component = self.component_of_node[edge.source];
        component == self.component_of_node[edge.target] && self.component_sizes[component] > 1
    }

    /// Container `ancestor` contains container `descendant` (at any depth).
    pub fn container_contains(&self, ancestor: usize, descendant: usize) -> bool {
        let mut current = self.containers[descendant].parent;
        while let Some(container) = current {
            if container == ancestor {
                return true;
            }
            current = self.containers[container].parent;
        }
        false
    }

    pub fn edge_multiplier(
        &self,
        edge: usize,
        primary_multiplier: f64,
        secondary_multiplier: f64,
    ) -> f64 {
        if self.edges[edge].primary {
            primary_multiplier
        } else {
            secondary_multiplier
        }
    }
}

fn fill_container_contents(
    containers: &mut [GraphContainer],
    index: usize,
    visited: &mut [bool],
    on_path: &mut HashSet<usize>,
) -> Result<(), String> {
    if !on_path.insert(index) {
        return Err("containers are nested in a cycle".into());
    }
    visited[index] = true;
    let mut all_nodes = containers[index].direct_nodes.clone();
    let mut nesting_height = 1;
    for child in containers[index].children.clone() {
        fill_container_contents(containers, child, visited, on_path)?;
        all_nodes.extend(containers[child].all_nodes.iter().copied());
        nesting_height = nesting_height.max(containers[child].nesting_height + 1);
    }
    containers[index].all_nodes = all_nodes;
    containers[index].nesting_height = nesting_height;
    on_path.remove(&index);
    Ok(())
}

/// Fans declared in the spec. A single-relation fan is dissolved.
fn build_fans(
    spec: &DiagramSpec,
    nodes: &[GraphNode],
    edges: &mut [GraphEdge],
) -> Result<Vec<Fan>, String> {
    let fan_order: Vec<(String, Option<String>)> = spec
        .fans
        .iter()
        .map(|fan| (fan.id.clone(), fan.label.clone()))
        .collect();
    let mut fan_edges: HashMap<String, Vec<usize>> = HashMap::new();
    let fan_of_edge: Vec<Option<String>> = spec
        .relations
        .iter()
        .map(|relation| relation.fan.clone())
        .collect();
    for (edge, fan) in fan_of_edge.iter().enumerate() {
        if let Some(fan) = fan {
            fan_edges.entry(fan.clone()).or_default().push(edge);
        }
    }
    let mut fans = Vec::new();
    for (id, label) in fan_order {
        let fan_edge_list = fan_edges.remove(&id).unwrap_or_default();
        if fan_edge_list.len() < 2 {
            continue;
        }
        let first = &edges[fan_edge_list[0]];
        let (direction, common_node) = if fan_edge_list
            .iter()
            .all(|&edge| edges[edge].source == first.source)
        {
            (FanDirection::Outgoing, first.source)
        } else if fan_edge_list
            .iter()
            .all(|&edge| edges[edge].target == first.target)
        {
            (FanDirection::Incoming, first.target)
        } else {
            return Err(format!("fan {id}: relations have no shared end"));
        };
        let member_nodes: Vec<usize> = fan_edge_list
            .iter()
            .map(|&edge| {
                if direction == FanDirection::Outgoing {
                    edges[edge].target
                } else {
                    edges[edge].source
                }
            })
            .collect();
        let mut members = Vec::new();
        for &member in &member_nodes {
            if !members.contains(&member) {
                members.push(member);
            }
        }
        let fan_index = fans.len();
        for &edge in &fan_edge_list {
            edges[edge].fan = Some(fan_index);
        }
        let technology = spec
            .fans
            .iter()
            .find(|fan| fan.id == id)
            .and_then(|fan| fan.technology.clone())
            .filter(|technology| !technology.trim().is_empty());
        fans.push(Fan {
            id,
            label: label.filter(|label| !label.trim().is_empty()),
            technology,
            edges: fan_edge_list,
            direction,
            common_node,
            member_nodes,
            members,
            blockable: false,
        });
    }
    let mut in_block = HashSet::new();
    for fan in &mut fans {
        let first_container = nodes[fan.members[0]].container;
        fan.blockable = fan.members.len() == fan.member_nodes.len()
            && !fan.members.contains(&fan.common_node)
            && fan
                .members
                .iter()
                .all(|&member| nodes[member].container == first_container)
            && fan.members.iter().all(|member| !in_block.contains(member));
        if fan.blockable {
            in_block.extend(fan.members.iter().copied());
        }
    }
    Ok(fans)
}

/// Temporary fan candidates: for every node, its outgoing and its incoming relations outside fans, main and secondary
/// together. A candidate has at least two distinct other ends, all in one container, none of them the node itself
/// or a target of a fan block.
fn free_fans(
    nodes: &[GraphNode],
    edges: &[GraphEdge],
    outgoing_edges: &[Vec<usize>],
    incoming_edges: &[Vec<usize>],
    fans: &[Fan],
) -> Vec<Fan> {
    let in_block: HashSet<usize> = fans
        .iter()
        .filter(|fan| fan.blockable)
        .flat_map(|fan| fan.members.iter().copied())
        .collect();
    let mut result = Vec::new();
    for (direction, lists) in [
        (FanDirection::Outgoing, outgoing_edges),
        (FanDirection::Incoming, incoming_edges),
    ] {
        for (node, list) in lists.iter().enumerate() {
            let free: Vec<usize> = list.iter().copied().filter(|&edge| edges[edge].fan.is_none()).collect();
            let member_nodes: Vec<usize> = free
                .iter()
                .map(|&edge| match direction {
                    FanDirection::Outgoing => edges[edge].target,
                    FanDirection::Incoming => edges[edge].source,
                })
                .collect();
            let mut members = Vec::new();
            for &member in &member_nodes {
                if !members.contains(&member) {
                    members.push(member);
                }
            }
            if members.len() < 2
                || members.contains(&node)
                || members.iter().any(|member| in_block.contains(member))
                || members.iter().any(|&member| nodes[member].container != nodes[members[0]].container)
            {
                continue;
            }
            let side = if direction == FanDirection::Outgoing { "out" } else { "in" };
            result.push(Fan {
                id: format!("free-{side}{node}"),
                label: None,
                technology: None,
                edges: free,
                direction,
                common_node: node,
                member_nodes,
                members,
                blockable: true,
            });
        }
    }
    result
}

/// Tarjan's strongly connected components without recursion. Returns each node's component index.
pub fn strongly_connected_components(node_count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut adjacency = vec![Vec::new(); node_count];
    for &(source, target) in edges {
        adjacency[source].push(target);
    }
    let mut discovery = vec![usize::MAX; node_count];
    let mut low_link = vec![0; node_count];
    let mut on_stack = vec![false; node_count];
    let mut component = vec![usize::MAX; node_count];
    let mut stack = Vec::new();
    let mut counter = 0;
    let mut component_count = 0;
    for root in 0..node_count {
        if discovery[root] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        discovery[root] = counter;
        low_link[root] = counter;
        counter += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&mut (node, ref mut next_neighbour)) = work.last_mut() {
            if *next_neighbour < adjacency[node].len() {
                let neighbour = adjacency[node][*next_neighbour];
                *next_neighbour += 1;
                if discovery[neighbour] == usize::MAX {
                    discovery[neighbour] = counter;
                    low_link[neighbour] = counter;
                    counter += 1;
                    stack.push(neighbour);
                    on_stack[neighbour] = true;
                    work.push((neighbour, 0));
                } else if on_stack[neighbour] {
                    low_link[node] = low_link[node].min(discovery[neighbour]);
                }
            } else {
                work.pop();
                if let Some(&(caller, _)) = work.last() {
                    low_link[caller] = low_link[caller].min(low_link[node]);
                }
                if low_link[node] == discovery[node] {
                    loop {
                        let member = stack.pop().expect("component stack is not empty");
                        on_stack[member] = false;
                        component[member] = component_count;
                        if member == node {
                            break;
                        }
                    }
                    component_count += 1;
                }
            }
        }
    }
    component
}

/// Layers of the component condensation: a layer is the longest path from a source. The second value — the node takes part in the flow.
pub fn dag_layers(
    node_count: usize,
    edges: &[(usize, usize)],
    component: &[usize],
) -> (Vec<i32>, Vec<bool>) {
    let component_count = component.iter().max().map_or(0, |max| max + 1);
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); component_count];
    let mut in_degree = vec![0; component_count];
    let mut in_flow = vec![false; node_count];
    for &(source, target) in edges {
        in_flow[source] = true;
        in_flow[target] = true;
        let (from, to) = (component[source], component[target]);
        if from == to || successors[from].contains(&to) {
            continue;
        }
        successors[from].push(to);
        in_degree[to] += 1;
    }
    let mut component_layer = vec![0i32; component_count];
    let mut queue: VecDeque<usize> = (0..component_count)
        .filter(|&index| in_degree[index] == 0)
        .collect();
    while let Some(current) = queue.pop_front() {
        for &next in &successors[current] {
            component_layer[next] = component_layer[next].max(component_layer[current] + 1);
            in_degree[next] -= 1;
            if in_degree[next] == 0 {
                queue.push_back(next);
            }
        }
    }
    (
        (0..node_count)
            .map(|node| component_layer[component[node]])
            .collect(),
        in_flow,
    )
}

/// Layer of a node outside the flow: from neighbours over any relation, source left of target. A lone node gets layer 0.
fn fill_layers_outside_flow(
    node_count: usize,
    edges: &[(usize, usize)],
    mut layer: Vec<i32>,
    mut known: Vec<bool>,
) -> Vec<i32> {
    for _ in 0..node_count {
        let mut changed = false;
        for node in 0..node_count {
            if known[node] {
                continue;
            }
            let mut votes = Vec::new();
            for &(source, target) in edges {
                if target == node && known[source] {
                    votes.push(layer[source] + 1);
                }
                if source == node && known[target] {
                    votes.push((layer[target] - 1).max(0));
                }
            }
            if votes.is_empty() {
                continue;
            }
            layer[node] = (votes.iter().sum::<i32>() as f64 / votes.len() as f64).round() as i32;
            known[node] = true;
            changed = true;
        }
        if !changed {
            break;
        }
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::tests::spec_from_json;

    #[test]
    fn finds_cycle_components() {
        let component = strongly_connected_components(4, &[(0, 1), (1, 2), (2, 0), (2, 3)]);
        assert_eq!(component[0], component[1]);
        assert_eq!(component[1], component[2]);
        assert_ne!(component[2], component[3]);
    }

    /// The direction rule: nodes stand level when the middle row of one lies among the rows of the other, otherwise
    /// one is above the other; for nodes of one cell it is the difference of their rows.
    #[test]
    fn rows_apart_by_the_rows_nodes_cover() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "relations":[{"from":"a","to":"b"},{"from":"b","to":"c"}]}"#,
        );
        // a covers three rows, b two, c one.
        let tall = DiagramGraph::with_spans(&spec, &[3, 2, 1]).unwrap();
        let apart = |rows: [i32; 3], from: usize, to: usize| tall.rows_apart(&rows, from, to);
        // c beside the top, the middle and the bottom row of a is level with it, in both directions.
        for row in 0..3 {
            assert_eq!((apart([0, 5, row], 0, 2), apart([0, 5, row], 2, 0)), (0, 0));
        }
        // b under a, c above a: counted between the nearest rows.
        assert_eq!((apart([0, 3, 9], 0, 1), apart([0, 3, 9], 1, 0)), (1, -1));
        assert_eq!((apart([2, 9, 0], 0, 2), apart([2, 9, 0], 2, 0)), (-2, 2));
        // b from row 2 has its middle row beside the last row of a: level. With a from row 2 and b from row 0 they
        // share row 2 only, off both middles: b is above a.
        assert_eq!(apart([0, 2, 9], 0, 1), 0);
        assert_eq!((apart([2, 0, 9], 0, 1), apart([2, 0, 9], 1, 0)), (-1, 1));
        let plain = DiagramGraph::from_spec(&spec).unwrap();
        for (from, to) in [(0, 0), (0, 4), (4, 0), (3, 2)] {
            assert_eq!(plain.rows_apart(&[from, to, 0], 0, 1), to - from);
        }
    }

    #[test]
    fn layers_follow_primary_flow() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"from":"a","to":"b","role":"main"},{"from":"b","to":"c","role":"main"},{"from":"c","to":"d"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.flow_layer, vec![0, 1, 2, 3]);
    }

    #[test]
    fn fan_members_and_groups() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],"fans":[{"id":"f"}],
               "relations":[{"from":"a","to":"b","fan":"f"},{"from":"a","to":"c","fan":"f"},{"from":"b","to":"c"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.fans.len(), 1);
        assert_eq!(graph.fans[0].direction, FanDirection::Outgoing);
        assert_eq!(graph.fans[0].members, vec![1, 2]);
        assert!(graph.fans[0].blockable);
        assert_eq!(graph.edges[0].group, graph.edges[1].group);
        assert_ne!(graph.edges[0].group, graph.edges[2].group);
    }

    #[test]
    fn free_fans_join_main_and_secondary_outside_fans() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "relations":[{"from":"a","to":"b","role":"main"},{"from":"a","to":"c","role":"secondary"},
                            {"from":"a","to":"d"},{"from":"b","to":"d"}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert!(graph.fans.is_empty());
        let out_a = graph.free_fans.iter().find(|fan| fan.id == "free-out0").unwrap();
        assert_eq!(out_a.members, vec![1, 2, 3]);
        assert!(graph.free_fans.iter().any(|fan| fan.id == "free-in3"));
        assert!(graph.edges.iter().all(|edge| edge.fan.is_none()));
    }

    #[test]
    fn container_tree_and_chain() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}],
               "containers":[{"id":"outer","contains":["inner","a"]},{"id":"inner","contains":["b"]}]}"#,
        );
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        assert_eq!(graph.containers[0].nesting_height, 2);
        assert_eq!(graph.containers[0].all_nodes.len(), 2);
        assert_eq!(graph.nodes[1].container_chain, vec![1, 0]);
        assert!(graph.container_contains(0, 1));
    }
}
