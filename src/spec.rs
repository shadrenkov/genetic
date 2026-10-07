//! Diagram spec: what to draw. Reads JSON and checks references between elements.
//! The spec knows nothing about layout or rendering; unknown fields are ignored.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct DiagramSpec {
    #[serde(default)]
    pub title: String,
    /// Diagram kind. The engine draws only architecture; an empty field also means architecture.
    #[serde(default)]
    pub kind: Option<String>,
    pub nodes: Vec<SpecNode>,
    #[serde(default)]
    pub containers: Vec<SpecContainer>,
    #[serde(default)]
    pub relations: Vec<SpecRelation>,
    #[serde(default)]
    pub fans: Vec<SpecFan>,
    /// Flows: ordered chains of nodes and containers.
    #[serde(default)]
    pub flows: Vec<SpecFlow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecFlow {
    pub id: String,
    /// left-to-right, top-to-bottom, left-to-right-top-to-bottom, auto, and the strict column and row.
    pub kind: String,
    /// Nodes and containers in order.
    pub items: Vec<String>,
    /// Flow containers are strictly the same size.
    #[serde(default)]
    pub same_size: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub technology: Option<String>,
    /// Node type from node.types.toml, for example frontend, backend, api, database, cloud, security, messagebus, external, person.
    #[serde(default = "default_node_type", rename = "type")]
    pub node_type: String,
    /// Icon name in the icon folder, without extension.
    #[serde(default)]
    pub icon: Option<String>,
    /// Target address of the node.
    #[serde(default)]
    pub href: Option<String>,
    /// Node border line; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
}

/// Line style of a node border, container frame or relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

impl LineStyle {
    /// Line style class in SVG with a leading space; a solid line has no class.
    pub fn class(self) -> &'static str {
        match self {
            LineStyle::Solid => "",
            LineStyle::Dashed => " line-dashed",
            LineStyle::Dotted => " line-dotted",
        }
    }
}

fn default_node_type() -> String {
    "backend".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecContainer {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Nodes and nested containers directly inside this container.
    #[serde(default)]
    pub contains: Vec<String>,
    #[serde(default)]
    pub href: Option<String>,
    /// Container type from node.types.toml: the frame takes the type's stroke colour and a pale tint of its fill.
    /// A container without a type is drawn in the neutral frame colours.
    #[serde(default, rename = "type")]
    pub container_type: Option<String>,
    /// Container frame line; dashed by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecRelation {
    #[serde(default)]
    pub id: Option<String>,
    pub from: String,
    pub to: String,
    /// Relation label; a long one wraps by words onto two or three lines.
    #[serde(default)]
    pub label: Option<String>,
    /// Relation technology: the bottom label line in square brackets.
    #[serde(default)]
    pub technology: Option<String>,
    /// `main` — a main relation: it sets the left-to-right flow. The rest are secondary.
    #[serde(default)]
    pub role: Option<String>,
    /// Fan the relation belongs to: relations with a shared end are drawn with one trunk.
    #[serde(default)]
    pub fan: Option<String>,
    /// Relation line; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// Target address of the relation: its line and label become a link.
    #[serde(default)]
    pub href: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecFan {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    /// Fan technology: the bottom line of the shared label in square brackets.
    #[serde(default)]
    pub technology: Option<String>,
}

impl SpecRelation {
    pub fn is_primary(&self) -> bool {
        self.role.as_deref() == Some("main")
    }
}

/// Spec and its file hash: the first 12 characters of the content's sha256.
pub struct LoadedSpec {
    pub spec: DiagramSpec,
    pub spec_hash: String,
}

pub fn load_spec(file: &Path) -> Result<LoadedSpec, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let spec: DiagramSpec =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", file.display()))?;
    validate_spec(&spec).map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(LoadedSpec {
        spec,
        spec_hash: short_hash(&bytes),
    })
}

pub fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl DiagramSpec {
    /// Relation id: the id field or `r<index>`.
    pub fn relation_id(&self, index: usize) -> String {
        self.relations[index]
            .id
            .clone()
            .unwrap_or_else(|| format!("r{index}"))
    }

    /// Direct container of each node and container: id → container id.
    pub fn parent_container_of(&self) -> HashMap<String, String> {
        let mut parent_of = HashMap::new();
        for container in &self.containers {
            for member in &container.contains {
                parent_of.insert(member.clone(), container.id.clone());
            }
        }
        parent_of
    }
}

/// Reference check: nodes are unique, container members exist and belong to one container,
/// relation ends exist and differ, relation fans are declared.
pub fn validate_spec(spec: &DiagramSpec) -> Result<(), String> {
    if let Some(kind) = &spec.kind
        && kind != "architecture"
    {
        return Err(format!(
            "diagram kind {kind}: the engine draws only architecture"
        ));
    }
    if spec.nodes.is_empty() {
        return Err("the spec has no nodes".into());
    }
    let mut node_ids = HashSet::new();
    for node in &spec.nodes {
        if !node_ids.insert(node.id.as_str()) {
            return Err(format!("node {} is duplicated", node.id));
        }
    }
    let container_ids: HashSet<&str> = spec
        .containers
        .iter()
        .map(|container| container.id.as_str())
        .collect();
    let mut owner_of: HashMap<&str, &str> = HashMap::new();
    for container in &spec.containers {
        for member in &container.contains {
            if !node_ids.contains(member.as_str()) && !container_ids.contains(member.as_str()) {
                return Err(format!(
                    "container {}: unknown member {member}",
                    container.id
                ));
            }
            if let Some(previous) = owner_of.insert(member, &container.id) {
                return Err(format!(
                    "{member} is listed in two containers: {previous} and {}",
                    container.id
                ));
            }
        }
    }
    let fan_ids: HashSet<&str> = spec.fans.iter().map(|fan| fan.id.as_str()).collect();
    for (index, relation) in spec.relations.iter().enumerate() {
        let relation_id = spec.relation_id(index);
        if !node_ids.contains(relation.from.as_str()) || !node_ids.contains(relation.to.as_str()) {
            return Err(format!("relation {relation_id}: unknown end"));
        }
        if relation.from == relation.to {
            return Err(format!("relation {relation_id}: self-loops are not supported"));
        }
        if let Some(fan) = &relation.fan
            && !fan_ids.contains(fan.as_str())
        {
            return Err(format!("relation {relation_id}: unknown fan {fan}"));
        }
    }
    let parent_of = spec.parent_container_of();
    let mut flow_ids = HashSet::new();
    for flow in &spec.flows {
        if !flow_ids.insert(flow.id.as_str()) {
            return Err(format!("flow {} is duplicated", flow.id));
        }
        if crate::flows::FlowKind::parse(&flow.kind).is_none() {
            return Err(format!(
                "flow {}: unknown kind {}; kinds: {}",
                flow.id,
                flow.kind,
                crate::flows::KIND_NAMES
            ));
        }
        if flow.items.len() < 2 {
            return Err(format!("flow {}: fewer than two items", flow.id));
        }
        let items: HashSet<&str> = flow.items.iter().map(String::as_str).collect();
        if items.len() != flow.items.len() {
            return Err(format!("flow {}: duplicate item", flow.id));
        }
        for item in &flow.items {
            if !node_ids.contains(item.as_str()) && !container_ids.contains(item.as_str()) {
                return Err(format!("flow {}: unknown item {item}", flow.id));
            }
            // An item inside another item of the same flow: order between them is undefined.
            let mut current = parent_of.get(item);
            while let Some(parent) = current {
                if items.contains(parent.as_str()) {
                    return Err(format!("flow {}: {item} lies inside {parent}", flow.id));
                }
                current = parent_of.get(parent);
            }
        }
        // Strict kinds take nodes of one container: a frame has no single cell, and a group that crosses frames
        // has no fixed relative cells.
        if crate::flows::FlowKind::parse(&flow.kind).is_some_and(|kind| kind.is_strict()) {
            for item in &flow.items {
                if container_ids.contains(item.as_str()) {
                    return Err(format!(
                        "flow {}: container {item} as an item of a {} flow is not supported yet; strict flows take nodes",
                        flow.id, flow.kind
                    ));
                }
                if parent_of.get(item) != parent_of.get(&flow.items[0]) {
                    return Err(format!(
                        "flow {}: items {} and {item} lie in different containers; a {} flow across containers is not supported yet",
                        flow.id, flow.items[0], flow.kind
                    ));
                }
            }
        }
    }
    crate::flows::unfold_strict(&spec.flows)?;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn spec_from_json(text: &str) -> DiagramSpec {
        let spec: DiagramSpec = serde_json::from_str(text).unwrap();
        validate_spec(&spec).unwrap();
        spec
    }

    #[test]
    fn rejects_unknown_relation_end() {
        let spec: DiagramSpec = serde_json::from_str(
            r#"{"nodes":[{"id":"a","name":"A"}],"relations":[{"from":"a","to":"b"}]}"#,
        )
        .unwrap();
        assert!(
            validate_spec(&spec)
                .unwrap_err()
                .contains("unknown end")
        );
    }

    #[test]
    fn rejects_member_in_two_containers() {
        let spec: DiagramSpec = serde_json::from_str(
            r#"{"nodes":[{"id":"a","name":"A"}],"containers":[{"id":"x","contains":["a"]},{"id":"y","contains":["a"]}]}"#,
        )
        .unwrap();
        assert!(
            validate_spec(&spec)
                .unwrap_err()
                .contains("two containers")
        );
    }

    #[test]
    fn ignores_unknown_fields() {
        spec_from_json(
            r#"{"title":"T","parent":{"doc":"x"},"nodes":[{"id":"a","name":"A","link":"x"}]}"#,
        );
    }
}
