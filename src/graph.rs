//! Diagram graph before layout: nodes, relations, container tree, strongly connected components, flow layers, fans.
//! Reads a validated spec and yields the indexes all layout stages use.

use crate::spec::DiagramSpec;
use std::collections::VecDeque;
use crate::hashing::{HashMap, HashSet};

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
    /// The area of the grid this container is; None — a container of the author.
    pub area: Option<crate::grid::GridArea>,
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

impl Fan {
    /// The shared node, then the members.
    pub fn nodes(&self) -> Vec<usize> {
        std::iter::once(self.common_node).chain(self.members.iter().copied()).collect()
    }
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
    /// The direction each relation is read in: the direction of the first flow of one axis whose two different items
    /// hold its ends, as the author wrote it; left to right for the others.
    pub edge_frame: Vec<crate::flows::Frame>,
    /// Rigid groups of the strict flows `column` and `row`: nodes with fixed relative slots.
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
    /// Nodes of the spec. The nodes after them are covered slots: a node that is `k` slots tall is followed by
    /// `k − 1` of them, standing right under it one by one. A covered slot has the container of its node and no
    /// relations; the layout keeps it under its node as a rigid group, so no other node takes the slot. Only the
    /// search sees covered slots: the slot layout, the routes and the picture work with the nodes of the spec.
    pub real_nodes: usize,
    /// Covered slots of each node of the spec, as node indexes: empty for a node of one slot.
    covered: Vec<std::ops::Range<usize>>,
    /// Rigid groups of the strict flows: the first ones of `rigid_groups`. The rest hold a tall node each.
    pub strict_groups: usize,
    /// Fans that are no block only because a target is tall: `allow_tall_fan_blocks` makes them blocks.
    tall_fan_blocks: Vec<usize>,
    /// The bindings of the grid: its rows and its columns over the cell containers. Empty without a grid.
    pub grid_bindings: Vec<crate::flows::Binding>,
    /// The rows and the columns of the grid that hold no node: no band of a binding, a frame of the drawing alone.
    pub grid_empty_bands: Vec<crate::grid::EmptyBand>,
    /// Room the heads of every relation take along its line at its start and its end, rails, in relation order;
    /// empty — every relation has the look of every relation: its arrowhead at the end.
    pub head_rails: Vec<[f64; 2]>,
    /// The box every head takes at the start and the end of its relation, rails: along the line from its end and
    /// across it on each side; zero for an end without a head. Labels keep clear of it.
    pub head_extents: Vec<[[f64; 2]; 2]>,
    /// How far every relation reaches from its middle at its source and at its target, pixels, as the multiport spaces
    /// its lanes (`geometry::multiport_reach`); empty — the routing lays no lanes.
    pub lane_reach: Vec<[f64; 2]>,
    /// How far the body of every relation reaches from its middle, pixels (`geometry::lane_bodies`), and the room
    /// its heads take along its line at its start and at its end, pixels (`looks::relation_head_reach`): past its
    /// head a lane is as wide as its body.
    pub lane_bodies: Vec<f64>,
    pub lane_heads: Vec<[f64; 2]>,
    /// How long the piece at each end of every relation must be for its corner and its head, pixels, at its source and
    /// at its target (`lines::end_piece_room`): a lane that moves the corner along the piece leaves it this much;
    /// empty — no such bound (a graph built without a spec's looks).
    pub end_piece_room: Vec<[f64; 2]>,
    /// The band of every relation as the routing keeps it, in relation order; empty — no relation is a band.
    pub band_rails: Vec<Option<crate::looks::BandRails>>,
    /// The look of every relation's line, in relation order; empty — every relation has the look of every relation.
    pub line_keys: Vec<Option<crate::looks::LineKey>>,
    /// The trunk group of every line group, by group: the group whose hub edges and trunk its lines share. The
    /// lines of a fan of several looks keep the group the fan had before its looks took groups of their own, so they
    /// still reach the shared node by one port and run one trunk, side by side. Empty — every group its own trunk.
    pub trunk_groups: Vec<u32>,
    /// The band chains of every relation, in relation order: the bands of its look (`band_chain`) that enter its
    /// source and those that leave its target. Empty — no relation continues a band of its look.
    pub band_chains: Vec<[Vec<usize>; 2]>,
}

impl DiagramGraph {
    /// The band of a relation, none for a line.
    pub fn band(&self, edge: usize) -> Option<crate::looks::BandRails> {
        self.band_rails.get(edge).copied().flatten()
    }

    /// Whether two relations make one band chain where they meet: two bands of one look (`LineKey`: colours, width,
    /// line, heads and band) — a flow the author drew as one.
    pub fn band_chain(&self, first: usize, second: usize) -> bool {
        self.band(first).is_some() && self.band(second).is_some() && self.line_keys.get(first) == self.line_keys.get(second)
    }

    /// Fills `band_chains` from the bands and the looks: for every band, the bands of its look that enter its source
    /// and those that leave its target — the pieces of a chain the band continues.
    pub fn link_band_chains(&mut self) {
        let count = self.edges.len();
        self.band_chains = (0..count)
            .map(|edge| {
                let (source, target) = (self.edges[edge].source, self.edges[edge].target);
                let partners = |end: usize, into: bool| -> Vec<usize> {
                    (0..count)
                        .filter(|&other| {
                            let data = &self.edges[other];
                            other != edge && data.source != data.target && (if into { data.target } else { data.source }) == end
                        })
                        .filter(|&other| self.band_chain(edge, other))
                        .collect()
                };
                if source == target { [Vec::new(), Vec::new()] } else { [partners(source, true), partners(target, false)] }
            })
            .collect();
        if self.band_chains.iter().all(|chains| chains[0].is_empty() && chains[1].is_empty()) {
            self.band_chains.clear();
        }
    }

    /// The bands that continue a relation's chain at one of its ends: entering its source (`at_target` false) or
    /// leaving its target.
    pub fn chain_partners(&self, edge: usize, at_target: bool) -> &[usize] {
        self.band_chains.get(edge).map_or(&[], |chains| chains[at_target as usize].as_slice())
    }

    /// Two cells of the grid: their frames may share a border, as neighbours of a band do.
    pub fn bound_neighbours(&self, first: usize, second: usize) -> bool {
        self.containers[first].area.is_some() && self.containers[second].area.is_some()
    }

    /// The graph of a spec where every node takes one slot.
    #[cfg(test)]
    pub fn from_spec(spec: &DiagramSpec) -> Result<DiagramGraph, String> {
        DiagramGraph::with_spans(spec, &[])
    }

    /// The graph of a spec whose nodes take `spans` slots of height each, in spec order; a missing span is 1.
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
                area: container.area,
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
        // Covered slots follow the nodes of the spec: each is a node with the name and the container of its owner.
        let real_nodes = nodes.len();
        let mut covered = Vec::with_capacity(real_nodes);
        for owner in 0..real_nodes {
            let first = nodes.len();
            for _ in 1..spans.get(owner).copied().unwrap_or(1) {
                nodes.push(nodes[owner].clone());
            }
            covered.push(first..nodes.len());
        }
        let tall = |node: usize| covered.get(node).is_some_and(|slots| !slots.is_empty());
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
            fill_container_contents(&mut containers, root, &mut visited, &mut HashSet::default())?;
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
        for (owner, slots) in covered.iter().enumerate() {
            for slot in slots.clone() {
                flow_layer[slot] = flow_layer[owner];
            }
        }

        let mut fans = build_fans(spec, &nodes, &mut edges)?;
        // A fan block stands in neighbouring slots of one line: a fan with a tall target is no block until the graph
        // of the search lets tall targets stand in a block (`allow_tall_fan_blocks`).
        let mut tall_fan_blocks = Vec::new();
        for (index, fan) in fans.iter_mut().enumerate() {
            if fan.members.iter().any(|&member| tall(member)) {
                if fan.blockable {
                    tall_fan_blocks.push(index);
                }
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
            tall_fan_blocks.retain(|&fan: &usize| {
                !fans[fan].members.iter().any(|&member| strict_items.contains(nodes[member].id.as_str()))
            });
        }
        let mut free_fans = free_fans(&nodes, &edges, &outgoing_edges, &incoming_edges, &fans);
        free_fans.retain(|fan| !fan.members.iter().any(|&member| tall(member)));
        let mut group_of_fan: HashMap<usize, u32> = HashMap::default();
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
                    group.slots.iter().map(|(item, _, _)| node_index[item.as_str()]).collect();
                let mut slots: Vec<(i32, i32)> = group.slots.iter().map(|&(_, row, column)| (row, column)).collect();
                if group_nodes.iter().any(|&node| tall(node)) {
                    // A row of the group is as high as its tallest node: the rows below step down past it, and
                    // every tall node takes its covered slots along.
                    let rows = slots.iter().map(|slot| slot.0).max().unwrap_or(0) + 1;
                    let mut top = vec![0; rows as usize + 1];
                    for row in 0..rows {
                        let height = (0..slots.len())
                            .filter(|&place| slots[place].0 == row)
                            .map(|place| covered[group_nodes[place]].len() as i32 + 1)
                            .max()
                            .unwrap_or(1);
                        top[row as usize + 1] = top[row as usize] + height;
                    }
                    for place in 0..slots.len() {
                        slots[place].0 = top[slots[place].0 as usize];
                        for (below, slot) in covered[group_nodes[place]].clone().enumerate() {
                            group_nodes.push(slot);
                            slots.push((slots[place].0 + below as i32 + 1, slots[place].1));
                        }
                    }
                }
                for &node in &group_nodes {
                    rigid_of_node[node] = Some(index);
                }
                crate::flows::RigidGroup {
                    height: slots.iter().map(|slot| slot.0).max().unwrap_or(0) + 1,
                    width: slots.iter().map(|slot| slot.1).max().unwrap_or(0) + 1,
                    nodes: group_nodes,
                    slots,
                }
            })
            .collect();
        // A tall node outside the strict flows is a rigid column of its own: the node and its covered slots.
        let strict_groups = rigid_groups.len();
        for (owner, slots) in covered.iter().enumerate() {
            if slots.is_empty() || rigid_of_node[owner].is_some() {
                continue;
            }
            let group_nodes: Vec<usize> = std::iter::once(owner).chain(slots.clone()).collect();
            for &node in &group_nodes {
                rigid_of_node[node] = Some(rigid_groups.len());
            }
            rigid_groups.push(crate::flows::RigidGroup {
                slots: (0..group_nodes.len() as i32).map(|row| (row, 0)).collect(),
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
                let items: Vec<crate::flows::FlowItem> = crate::flows::ordered_items(flow)
                    .into_iter()
                    .map(|item| match node_index.get(item.as_str()) {
                        Some(&node) => crate::flows::FlowItem::Node(node),
                        None => crate::flows::FlowItem::Container(container_index[item.as_str()]),
                    })
                    .collect();
                // The line of a strict flow, read from the slots of its rigid group.
                let along: Vec<i32> = if kind.is_strict() {
                    items
                        .iter()
                        .filter_map(|item| match *item {
                            crate::flows::FlowItem::Node(node) => rigid_of_node[node].map(|group| {
                                let group: &crate::flows::RigidGroup = &rigid_groups[group];
                                let place = group.nodes.iter().position(|&other| other == node).expect("node of the group");
                                if kind == crate::flows::FlowKind::Column { group.slots[place].0 } else { group.slots[place].1 }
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
                    offsets: along.iter().map(|slot| slot - along[0]).collect(),
                    binding: crate::flows::Binding::of_flow(kind, &items),
                    items,
                }
            })
            .collect();
        // Strict fans: the relations that leave one node for two or more items of one strict flow, or enter it from two
        // or more. A relation in and a relation out are a chain through the node, not a fan: they keep no side and are
        // routed like any relation. A relation joins the first such flow in spec order.
        let mut strict_fans: Vec<crate::flows::StrictFan> = Vec::new();
        let mut strict_fan_of_edge: Vec<Option<usize>> = vec![None; edges.len()];
        for (flow_index, flow) in flows.iter().enumerate() {
            if !flow.kind.is_strict() {
                continue;
            }
            let on_line = |node: usize| flow.items.contains(&crate::flows::FlowItem::Node(node));
            for node in 0..node_count {
                for outgoing in [true, false] {
                    let fan_edges: Vec<usize> = (0..edges.len())
                        .filter(|&edge| strict_fan_of_edge[edge].is_none())
                        .filter(|&edge| {
                            let (source, target) = (edges[edge].source, edges[edge].target);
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
        // The frame of a relation: the first flow of one axis with its ends in two different items.
        let mut edge_frame = vec![crate::flows::Frame::default(); edges.len()];
        let mut framed = vec![false; edges.len()];
        for (spec_flow, flow) in spec.flows.iter().zip(&flows) {
            let Some(frame) = crate::flows::Frame::of_kind(&spec_flow.kind) else { continue };
            let item_of = |node: usize| {
                flow.items.iter().position(|&item| match item {
                    crate::flows::FlowItem::Node(other) => other == node,
                    crate::flows::FlowItem::Container(container) => containers[container].all_nodes.contains(&node),
                })
            };
            for (edge, graph_edge) in edges.iter().enumerate() {
                if framed[edge] {
                    continue;
                }
                if let (Some(source), Some(target)) = (item_of(graph_edge.source), item_of(graph_edge.target))
                    && source != target
                {
                    (edge_frame[edge], framed[edge]) = (frame, true);
                }
            }
        }
        let grid_bindings = crate::grid::bindings(&containers);
        Ok(DiagramGraph {
            edge_frame,
            grid_bindings,
            grid_empty_bands: crate::grid::empty_bands(spec),
            head_rails: Vec::new(),
            head_extents: Vec::new(),
            lane_reach: Vec::new(),
            lane_bodies: Vec::new(),
            lane_heads: Vec::new(),
            end_piece_room: Vec::new(),
            line_keys: Vec::new(),
            band_rails: Vec::new(),
            trunk_groups: Vec::new(),
            band_chains: Vec::new(),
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
            tall_fan_blocks,
        })
    }

    /// Fans with a tall target stand as blocks too: in a column the next target starts
    /// below the slots the previous one covers, in a row their tops align. The temporary fans are found again
    /// around the new blocks.
    pub fn allow_tall_fan_blocks(&mut self) {
        if self.tall_fan_blocks.is_empty() {
            return;
        }
        for &fan in &self.tall_fan_blocks {
            self.fans[fan].blockable = true;
        }
        let mut free = free_fans(&self.nodes, &self.edges, &self.outgoing_edges, &self.incoming_edges, &self.fans);
        free.retain(|fan| fan.members.iter().all(|&member| self.covered_slots(member).is_empty()));
        self.free_fans = free;
    }

    /// Covered slots of a node, as node indexes, from the one right under it down: empty for a node of one slot
    /// and for a covered slot.
    pub fn covered_slots(&self, node: usize) -> std::ops::Range<usize> {
        self.covered.get(node).cloned().unwrap_or(0..0)
    }

    /// Slots of height a node takes; a covered slot is one slot.
    pub fn span_of(&self, node: usize) -> i32 {
        self.covered_slots(node).len() as i32 + 1
    }

    /// Rows from one node to another by the rows they cover. 0 — the nodes stand `level`. Otherwise positive — `to`
    /// is below `from`, negative — above: the rows between the nearest rows of the two, and 1 for nodes that share
    /// only rows off their middles. For nodes of one slot it is the difference of their rows.
    pub fn rows_apart(&self, row: &[i32], from: usize, to: usize) -> i32 {
        let (from_last, to_last) = (row[from] + self.span_of(from) - 1, row[to] + self.span_of(to) - 1);
        if level((row[from], from_last), (row[to], to_last)) {
            0
        } else if row[to] > from_last {
            row[to] - from_last
        } else if to_last < row[from] {
            to_last - row[from]
        } else {
            (middle(row[to], to_last) - middle(row[from], from_last)).signum()
        }
    }

    /// The node a covered slot belongs to; a node of the spec is its own.
    pub fn owner_of(&self, node: usize) -> usize {
        if node < self.real_nodes {
            return node;
        }
        (0..self.real_nodes).find(|&owner| self.covered[owner].contains(&node)).expect("a covered slot has a node")
    }

    /// Puts every covered slot under its node. Genes read from a layout file hold the slots of the nodes of the
    /// spec only: the covered slots are rebuilt here.
    pub fn restore_covered(&self, genes: &mut crate::genes::Genes) {
        genes.row.resize(self.nodes.len(), 0);
        genes.column.resize(self.nodes.len(), 0);
        for owner in 0..self.real_nodes {
            for (below, slot) in self.covered[owner].clone().enumerate() {
                genes.row[slot] = genes.row[owner] + below as i32 + 1;
                genes.column[slot] = genes.column[owner];
            }
        }
    }

    /// Every placed covered slot stands under its node, one by one.
    pub fn covered_hold(&self, genes: &crate::genes::Genes, placed: &[bool]) -> bool {
        (0..self.real_nodes).all(|owner| {
            self.covered[owner].clone().enumerate().all(|(below, slot)| {
                !placed[slot]
                    || (placed[owner]
                        && genes.row[slot] == genes.row[owner] + below as i32 + 1
                        && genes.column[slot] == genes.column[owner])
            })
        })
    }

    /// The genes as a layout file keeps them: the slots of the nodes of the spec, without the covered ones.
    pub fn stored_genes(&self, genes: &crate::genes::Genes) -> crate::genes::Genes {
        let mut stored = genes.clone();
        stored.row.truncate(self.real_nodes);
        stored.column.truncate(self.real_nodes);
        stored
    }

    /// The hash of the structure the search works on, the first 12 characters of a sha256: nodes with their ids, the
    /// slots they span and their containers; containers with their parents and members; relations with their ends,
    /// role, fan and line group; fans; flows; the grid; the rails of heads and bands; which relations share a look.
    /// A text enters only by being there or not; links, icons, colours and style never: a layout of the same hash fits
    /// the spec. Pieces of plain numbers are written by `Debug`.
    pub fn structure_hash(&self) -> String {
        use std::fmt::Write;
        let mut text = String::new();
        for node in 0..self.real_nodes {
            let _ = writeln!(text, "node {} {} {:?}", self.nodes[node].id, self.span_of(node), self.nodes[node].container);
        }
        for container in &self.containers {
            let (id, parent, nodes) = (&container.id, container.parent, &container.direct_nodes);
            let _ = writeln!(text, "container {id} {parent:?} {nodes:?} {} {}", container.typed, area_text(container.area));
        }
        for edge in &self.edges {
            let (id, source, target, fan, group) = (&edge.id, edge.source, edge.target, edge.fan, edge.group);
            let _ = writeln!(text, "edge {id} {source} {target} {} {fan:?} {group} {}", edge.primary, edge.has_label());
        }
        for fan in &self.fans {
            let labelled = fan.label.is_some() || fan.technology.is_some();
            let _ = writeln!(text, "fan {} {:?} {} {:?} {} {labelled}", fan.id, fan.direction, fan.common_node, fan.edges, fan.blockable);
        }
        // A line look enters by the relations it is compatible with at either end, not by its colours.
        let keys = &self.line_keys;
        let class = |edge: usize, outgoing: bool| {
            (0..keys.len()).find(|&other| crate::looks::LineKey::compatible(&keys[other], &keys[edge], outgoing))
        };
        let looks: Vec<(Option<usize>, Option<usize>)> = (0..keys.len()).map(|edge| (class(edge, true), class(edge, false))).collect();
        let bands: Vec<_> = self.grid_empty_bands.iter().map(|band| (band.axis, band.band, band.before, band.typed)).collect();
        let _ = writeln!(text, "flows {:?}", self.flows);
        // The frames of the relations read in a flow: the score reads them, and a backward kind gives the same flows.
        // Written only when a relation has one, so a diagram without such flows keeps the hash it had.
        if self.edge_frame.iter().any(|&frame| frame != crate::flows::Frame::Right) {
            let _ = writeln!(text, "frames {:?}", self.edge_frame);
        }
        let _ = writeln!(text, "rigid {:?} {} {:?}", self.rigid_groups, self.strict_groups, self.strict_fans);
        let _ = writeln!(text, "grid {:?} {bands:?}", self.grid_bindings);
        let _ = writeln!(text, "heads {:?} {:?} {:?}", self.head_rails, self.head_extents, self.band_rails);
        let _ = writeln!(text, "looks {looks:?} {:?}", self.trunk_groups);
        crate::spec::short_hash(text.as_bytes())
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

    /// Relations of one fan whose lines may not share a stroke — another colour, width or line, or another head at
    /// either end (`keys`, in relation order) — take a line group of their own each and stay in the fan; the
    /// fan's group stays their trunk group (`trunk_group`). A fan of several such groups with a band among them is no block.
    pub fn separate_incompatible(&mut self, keys: &[Option<crate::looks::LineKey>]) {
        let mut next = self.edges.iter().map(|edge| edge.group).max().unwrap_or(0);
        for fan in &mut self.fans {
            let outgoing = fan.direction == FanDirection::Outgoing;
            // The first relation of every class of compatible relations, and the class of each relation.
            let mut firsts: Vec<usize> = Vec::new();
            let classes: Vec<usize> = fan
                .edges
                .iter()
                .map(|&edge| match firsts.iter().position(|&first| crate::looks::LineKey::compatible(&keys[first], &keys[edge], outgoing)) {
                    Some(class) => class,
                    None => {
                        firsts.push(edge);
                        firsts.len() - 1
                    }
                })
                .collect();
            if firsts.len() < 2 {
                continue;
            }
            if self.trunk_groups.is_empty() {
                self.trunk_groups = (0..=next).collect();
            }
            let trunk = self.edges[fan.edges[0]].group;
            let groups: Vec<u32> = (0..firsts.len())
                .map(|class| match class {
                    0 => trunk,
                    _ => {
                        next += 1;
                        self.trunk_groups.push(trunk);
                        next
                    }
                })
                .collect();
            for (&edge, class) in fan.edges.iter().zip(classes) {
                self.edges[edge].group = groups[class];
            }
            // Its lines share a block's trunk and spine as a multiport; a band needs a corridor of its own.
            if fan.edges.iter().any(|&edge| keys[edge].as_ref().is_some_and(crate::looks::LineKey::is_band)) {
                fan.blockable = false;
            }
        }
    }

    /// The group whose hub edges and trunk a relation shares: its own group, or for a relation of a fan of several
    /// looks the group the whole fan had.
    pub fn trunk_group(&self, edge: usize) -> u32 {
        self.trunk_of(self.edges[edge].group)
    }

    /// Whether another relation of `edge`'s declared fan into a shared node must cross the frame of `container` — the
    /// frame holds exactly one of its ends: the fan's trunk crosses that border on its way to the shared node, and
    /// `edge`, entering the frame to join its own trunk and leaving it with the trunk, pays no crossing of its own
    /// there. The routing prices no such step, and the score counts no such crossing. A
    /// fan out of a shared node gets no such pass: a member that has left its trunk crosses a frame on its own.
    pub fn fan_crosses(&self, edge: usize, container: usize) -> bool {
        let Some(fan) = self.edges[edge].fan.filter(|&fan| self.fans[fan].direction == FanDirection::Incoming) else { return false };
        self.fans[fan].edges.iter().any(|&other| {
            let data = &self.edges[other];
            other != edge && self.nodes[data.source].container_chain.contains(&container) != self.nodes[data.target].container_chain.contains(&container)
        })
    }

    /// The trunk group of a line group.
    pub fn trunk_of(&self, group: u32) -> u32 {
        self.trunk_groups.get(group as usize).copied().unwrap_or(group)
    }

    /// Two relations join the same pair of nodes, in either direction.
    pub fn same_node_pair(&self, first: usize, second: usize) -> bool {
        let (a, b) = (&self.edges[first], &self.edges[second]);
        (a.source == b.source && a.target == b.target) || (a.source == b.target && a.target == b.source)
    }

    /// Relations touching the nodes.
    pub fn edges_touching(&self, nodes: &[usize]) -> Vec<usize> {
        let mut seen = HashSet::default();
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
}

/// The area of a container as the structure hash writes it: an area of one band on each axis in the text of the cell
/// it always was, so the hashes of such diagrams keep their value; a longer span by `Debug`.
fn area_text(area: Option<crate::grid::GridArea>) -> String {
    let band = |span: Option<crate::grid::BandSpan>| span.map(|span| span.first);
    match area {
        Some(area) if [area.row, area.column].into_iter().flatten().all(|span| span.first == span.last) => {
            format!("Some(CellRef {{ row: {:?}, column: {:?} }})", band(area.row), band(area.column))
        }
        area => format!("{area:?}"),
    }
}

/// Two nodes covering the rows `a` and `b`, first and last, stand level: the middle row of one, the row of its side
/// ports, lies among the rows of the other. The score and the router read the rows apart by it.
pub fn level(a: (i32, i32), b: (i32, i32)) -> bool {
    (b.0..=b.1).contains(&middle(a.0, a.1)) || (a.0..=a.1).contains(&middle(b.0, b.1))
}

/// The middle row of the rows from `first` to `last`; the upper one of two.
fn middle(first: i32, last: i32) -> i32 {
    first + (last - first) / 2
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

/// The explicit fans: those the spec names. A single-relation fan is dissolved.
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
    let mut fan_edges: HashMap<String, Vec<usize>> = HashMap::default();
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
    let mut in_block = HashSet::default();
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
    /// one is above the other; for nodes of one slot it is the difference of their rows.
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
