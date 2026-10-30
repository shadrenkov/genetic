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
    /// Diagram kind: `architecture` — a layout found by the search; `sequence` — nodes in a row with a trunk under
    /// each and the relations between the trunks in their order, drawn at once; `gantt` — dated works on a time
    /// scale, drawn at once. An empty field means architecture.
    #[serde(default)]
    pub kind: Option<String>,
    /// The time scale of a Gantt chart: its segments back to back, each with its first and last day and its unit.
    #[serde(default, deserialize_with = "scale_segments")]
    pub scale: Option<Vec<SpecScale>>,
    /// The today line of a Gantt chart shown without scripts, `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`; without it, the
    /// day of drawing.
    #[serde(default)]
    pub today: Option<String>,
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
    /// Look of the picture: what moves and how the nodes look. Changes neither the layout nor the score.
    #[serde(default)]
    pub style: Style,
}

/// The `style` block of a spec. An unknown key is an error: a misspelt key would silently change nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// The signals of the relations: dots, their words and replies; in a sequence, their rounds. Off unless the
    /// spec asks for them: a picture at rest holds still.
    #[serde(skip_serializing_if = "is_switched_off")]
    pub animation: Switch,
    /// The face of a node: `plain` — its fill alone; `lit` — a light wash over it.
    #[serde(skip_serializing_if = "is_plain")]
    pub face: Face,
    /// A soft shadow under every node, in the light theme. Off unless the spec asks for it.
    #[serde(skip_serializing_if = "is_switched_off")]
    pub shadow: Switch,
    /// The activations of a sequence: the bars on the trunks. Found by the engine unless the spec says otherwise.
    #[serde(skip_serializing_if = "is_auto", deserialize_with = "activations_of")]
    pub activations: Activations,
    /// The keys the block had before: each is an error that says what took its place.
    #[serde(rename = "signal_animation", skip_serializing, deserialize_with = "retired_signals")]
    retired_signals: (),
    #[serde(rename = "node_shadow", skip_serializing, deserialize_with = "retired_shadow")]
    retired_shadow: (),
    #[serde(rename = "hint_animation", skip_serializing, deserialize_with = "retired_hints")]
    retired_hints: (),
}

impl Default for Style {
    fn default() -> Style {
        Style {
            animation: Switch::Off,
            face: Face::Plain,
            shadow: Switch::Off,
            activations: Activations::Auto,
            retired_signals: (),
            retired_shadow: (),
            retired_hints: (),
        }
    }
}

fn retired_signals<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom("style.signal_animation is now style.animation"))
}

fn retired_shadow<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom("style.node_shadow is now style.shadow"))
}

fn retired_hints<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom("style.hint_animation is gone: a hint always appears with motion, its mark does not pulse"))
}

fn is_auto(value: &Activations) -> bool {
    *value == Activations::Auto
}

/// The activations of a sequence: `auto` — the engine reads calls and replies and the marks of the relations
/// correct it; `marked` — the marks of the relations alone; `off` — no bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Activations {
    Auto,
    Marked,
    Off,
}

/// Reads the value by hand: the error names the key and the values it takes.
fn activations_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Activations, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "auto" => Ok(Activations::Auto),
        "marked" => Ok(Activations::Marked),
        "off" => Ok(Activations::Off),
        _ => Err(serde::de::Error::custom(format!(
            "style.activations \"{value}\": it is \"auto\", \"marked\" or \"off\""
        ))),
    }
}

fn is_switched_off(value: &Switch) -> bool {
    *value == Switch::Off
}

/// A part of the look that is there or not: `on` or `off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Switch {
    On,
    Off,
}

fn is_plain(value: &Face) -> bool {
    *value == Face::Plain
}

/// The face of a node: `plain` — its fill alone; `lit` — a light wash over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    Plain,
    Lit,
}

/// A segment of the time scale of a Gantt chart: days `YYYY-MM-DD` or times `YYYY-MM-DDTHH:MM` and a unit —
/// `years`, `halves`, `quarters`, `months`, `weeks`, `days` or `hours`.
#[derive(Debug, Clone, Deserialize)]
pub struct SpecScale {
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
}

/// The scale is a list of segments; anything else is an error that says so.
fn scale_segments<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<SpecScale>>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Array(_) => serde_json::from_value(value).map(Some).map_err(serde::de::Error::custom),
        _ => Err(serde::de::Error::custom("scale is a list of segments back to back, each {\"start\", \"end\", \"unit\"}")),
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpecFlow {
    pub id: String,
    /// left-to-right, top-to-bottom, left-to-right-top-to-bottom, auto — the default —, and the strict column and row.
    #[serde(default = "default_flow_kind")]
    pub kind: String,
    /// Nodes and containers in order.
    pub items: Vec<String>,
    /// Flow containers are strictly the same size.
    #[serde(default)]
    pub same_size: bool,
}

fn default_flow_kind() -> String {
    "auto".to_string()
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
    /// Picture name in the picture folder, without extension: a large drawing in the left part of the node.
    #[serde(default)]
    pub picture: Option<String>,
    /// Target address of the node.
    #[serde(default)]
    pub href: Option<String>,
    /// Node border line; solid by default.
    #[serde(default)]
    pub line: Option<LineStyle>,
    /// Cut lower right corner: `auto` — filled with the stroke colour of the type, `empty` — with the canvas
    /// colour, or a hex colour `#rgb` / `#rrggbb`. No corner by default.
    #[serde(default)]
    pub corner: Option<String>,
    /// Table under the name and the description: rows of cell texts, no header. A short row is padded with empty
    /// cells. A node with a table may be taller than one cell.
    #[serde(default)]
    pub table: Vec<Vec<String>>,
    /// The look of the node alone: its volume. Changes neither the layout nor the score.
    #[serde(default)]
    pub style: NodeStyle,
    /// In a Gantt chart: the first day of a work, or the day of a milestone, `YYYY-MM-DD`.
    #[serde(default)]
    pub start: Option<String>,
    /// In a Gantt chart: the last day of a work, `YYYY-MM-DD`; a node without it is a milestone.
    #[serde(default)]
    pub end: Option<String>,
    /// In a Gantt chart: how much of a work is done, percent from 0 to 100.
    #[serde(default)]
    pub progress: Option<f64>,
}

/// The `style` block of a node. An unknown key is an error, as in the `style` of the diagram.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NodeStyle {
    #[serde(deserialize_with = "volume_of")]
    pub volume: Volume,
}

/// The volume of a node under its face: `flat` — none; `thin` and `thick` — a tile, the outline of the face swept
/// down; `stack` — two more cards of the node behind the face, down and to the right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Volume {
    #[default]
    Flat,
    Thin,
    Thick,
    Stack,
}

/// Reads the value by hand: the error names the key and the values it takes.
fn volume_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Volume, D::Error> {
    let value = String::deserialize(deserializer)?;
    match value.as_str() {
        "flat" => Ok(Volume::Flat),
        "thin" => Ok(Volume::Thin),
        "thick" => Ok(Volume::Thick),
        "stack" => Ok(Volume::Stack),
        _ => Err(serde::de::Error::custom(format!(
            "style.volume \"{value}\": it is \"flat\", \"thin\", \"thick\" or \"stack\""
        ))),
    }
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
    /// A paragraph under the label of a group of a Gantt chart, in the column on the left.
    #[serde(default)]
    pub description: Option<String>,
    /// A picture left of the label of a group of a Gantt chart: a file of the picture folder, as of a node.
    #[serde(default)]
    pub picture: Option<String>,
    /// Nodes and nested containers directly inside this container. In a sequence a container may hold relations,
    /// named by their `id`, and containers of relations instead: a block of steps.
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
    /// Word carried by the signal dots of the relation: what travels from `from` to `to`. A list gives variants:
    /// every dot carries one of them.
    #[serde(default)]
    pub signal: Option<SignalWords>,
    /// Word carried by dots that travel back, from `to` to `from`, or a list of variants. Its presence turns the
    /// backward dots on; an empty string gives backward dots without a word.
    #[serde(default)]
    pub reply: Option<SignalWords>,
    /// Hint of the relation: two or three explaining paragraphs shown while the pointer is on the relation.
    /// An empty line separates paragraphs; `<b>…</b>` marks words.
    #[serde(default)]
    pub hint: Option<String>,
    /// In a sequence: `true` — the arrow opens an activation on `to`; `false` — it opens none even where the
    /// engine would. Absent — the engine decides.
    #[serde(default)]
    pub activate: Option<bool>,
    /// In a sequence: `true` — the arrow closes the top activation of `from`; `false` — it does not answer the
    /// call that opened it. Absent — the engine decides.
    #[serde(default)]
    pub deactivate: Option<bool>,
}

/// Longest hint, in characters with its marks: three short paragraphs.
pub const HINT_MAX_CHARS: usize = 600;

/// Longest word of the signal dots, in characters.
pub const SIGNAL_WORD_MAX_CHARS: usize = 24;
/// Most variants of the word of one direction.
pub const SIGNAL_WORDS_MAX: usize = 6;

/// Word of the signal dots of one direction: one word, or variants dealt to the dots in turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SignalWords {
    One(String),
    Several(Vec<String>),
}

impl SignalWords {
    pub fn words(&self) -> &[String] {
        match self {
            SignalWords::One(word) => std::slice::from_ref(word),
            SignalWords::Several(words) => words,
        }
    }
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

/// Spec and its hashes, each the first 12 characters of a sha256.
pub struct LoadedSpec {
    pub spec: DiagramSpec,
    /// Of the whole file: the picture carries it.
    pub spec_hash: String,
    /// The whole file as it was read: the picture carries it too.
    pub text: String,
    /// Of the spec without the `style` of the diagram and of its nodes: the layout carries it, since a style
    /// changes the picture and never the layout.
    pub layout_hash: String,
}

pub fn load_spec(file: &Path) -> Result<LoadedSpec, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let spec = spec_of(&bytes).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", file.display()))?;
    if let Some(object) = value.as_object_mut() {
        object.shift_remove("style");
        if let Some(nodes) = object.get_mut("nodes").and_then(|nodes| nodes.as_array_mut()) {
            for node in nodes.iter_mut().filter_map(|node| node.as_object_mut()) {
                node.shift_remove("style");
            }
        }
    }
    Ok(LoadedSpec {
        spec,
        spec_hash: short_hash(&bytes),
        layout_hash: short_hash(value.to_string().as_bytes()),
        text: String::from_utf8(bytes).map_err(|error| format!("{}: {error}", file.display()))?,
    })
}

/// The spec of a JSON text, checked. A node of a Gantt chart that names no type is planned: the source tells a
/// missing type from the default type of the other kinds.
pub fn spec_of(bytes: &[u8]) -> Result<DiagramSpec, String> {
    let mut spec: DiagramSpec = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if spec.is_gantt() {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        let nodes = value.get("nodes").and_then(|nodes| nodes.as_array());
        for (node, source) in spec.nodes.iter_mut().zip(nodes.into_iter().flatten()) {
            if source.get("type").is_none() {
                node.node_type = crate::gantt::DEFAULT_STATUS.to_string();
            }
        }
    }
    validate_spec(&spec)?;
    Ok(spec)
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

    /// A sequence: drawn without a search, see `sequence.rs`.
    pub fn is_sequence(&self) -> bool {
        self.kind.as_deref() == Some("sequence")
    }

    /// A Gantt chart: drawn without a search, see `gantt.rs`.
    pub fn is_gantt(&self) -> bool {
        self.kind.as_deref() == Some("gantt")
    }

    /// A kind drawn at once, without a search and without a layout file.
    pub fn is_direct(&self) -> bool {
        self.is_sequence() || self.is_gantt()
    }

    /// The commands that work on the search refuse a kind drawn at once with this message.
    pub fn refuse_direct(&self, file: &Path) -> Result<(), String> {
        match self.is_direct() {
            true => Err(format!(
                "{}: a {} is drawn at once, without a search and without a layout: use draw or redraw",
                file.display(),
                self.kind_name()
            )),
            false => Ok(()),
        }
    }

    /// The name of a kind drawn at once, as the messages say it.
    fn kind_name(&self) -> &'static str {
        if self.is_gantt() { "gantt chart" } else { "sequence" }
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
/// relation ends exist and differ — a sequence alone takes a relation of a node to itself — relation fans are
/// declared. A sequence has no fans and no flows, and the nodes of each of its containers stand side by side.
/// A container of a sequence that holds relations is a block of steps: it holds no nodes, no empty block, and its
/// steps follow one another in the list of relations. No container of a sequence is empty.
/// A node corner value: `auto`, `empty` or a hex colour of three or six digits.
fn is_corner(value: &str) -> bool {
    match value.strip_prefix('#') {
        Some(digits) => matches!(digits.len(), 3 | 6) && digits.chars().all(|digit| digit.is_ascii_hexdigit()),
        None => value == "auto" || value == "empty",
    }
}

pub fn validate_spec(spec: &DiagramSpec) -> Result<(), String> {
    if let Some(kind) = &spec.kind
        && kind != "architecture"
        && kind != "sequence"
        && kind != "gantt"
    {
        return Err(format!(
            "diagram kind {kind}: the engine draws architecture, sequence and gantt"
        ));
    }
    if spec.is_gantt() {
        crate::gantt::validate(spec)?;
    }
    let sequence = spec.is_sequence();
    if sequence && !spec.fans.is_empty() {
        return Err("fans: a sequence has no fans".into());
    }
    if sequence && !spec.flows.is_empty() {
        return Err("flows: a sequence has no flows; its nodes stand in the order of the spec".into());
    }
    if !sequence && spec.style.activations != Activations::Auto {
        return Err("style.activations: activations are drawn in a sequence".into());
    }
    if spec.nodes.is_empty() {
        return Err("the spec has no nodes".into());
    }
    let mut node_ids = HashSet::new();
    for node in &spec.nodes {
        if !node_ids.insert(node.id.as_str()) {
            return Err(format!("node {} is duplicated", node.id));
        }
        if let Some(corner) = &node.corner
            && !is_corner(corner)
        {
            return Err(format!("node {}: corner {corner}: auto, empty or a hex colour #rgb or #rrggbb", node.id));
        }
        for (index, row) in node.table.iter().enumerate() {
            if row.is_empty() {
                return Err(format!("node {}: row {} of the table has no cells", node.id, index + 1));
            }
            if row.iter().any(|cell| cell.contains('\n')) {
                return Err(format!("node {}: a cell of row {} of the table is not one line", node.id, index + 1));
            }
            for cell in row {
                crate::text::cell_runs(cell)
                    .map_err(|problem| format!("node {}: row {} of the table: {problem}", node.id, index + 1))?;
            }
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
            // A member is a node or a container first; what is neither may be a relation named by its `id`: a
            // step of a block of a sequence.
            if !node_ids.contains(member.as_str()) && !container_ids.contains(member.as_str()) {
                let relations = spec.relations.iter().filter(|relation| relation.id.as_ref() == Some(member)).count();
                match (relations, sequence) {
                    (1, true) => {}
                    (0, true) => {
                        return Err(format!(
                            "container {}: unknown member {member}; a member is a node, a container or the id of a relation",
                            container.id
                        ));
                    }
                    (0, false) => return Err(format!("container {}: unknown member {member}", container.id)),
                    (1, false) => {
                        return Err(format!(
                            "container {}: relation {member} — blocks of relations are drawn in a sequence",
                            container.id
                        ));
                    }
                    _ => return Err(format!("container {}: {relations} relations have the id {member}", container.id)),
                }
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
        if relation.from == relation.to && !sequence {
            return Err(format!("relation {relation_id}: self-loops are not supported"));
        }
        if spec.is_gantt() && relation.fan.is_some() {
            return Err(format!("relation {relation_id}: fan — a Gantt chart has no fans"));
        }
        if sequence && relation.fan.is_some() {
            return Err(format!("relation {relation_id}: fan — a sequence has no fans"));
        }
        for (field, mark) in [("activate", relation.activate), ("deactivate", relation.deactivate)] {
            if mark.is_some() && !sequence {
                return Err(format!("relation {relation_id}: {field} — activations are drawn in a sequence"));
            }
        }
        if let Some(fan) = &relation.fan
            && !fan_ids.contains(fan.as_str())
        {
            return Err(format!("relation {relation_id}: unknown fan {fan}"));
        }
        for (field, words) in [("signal", &relation.signal), ("reply", &relation.reply)] {
            let Some(words) = words else { continue };
            if let SignalWords::Several(variants) = words {
                if variants.is_empty() || variants.len() > SIGNAL_WORDS_MAX {
                    return Err(format!(
                        "relation {relation_id}: {field} lists {} variants; it is one word or 1 to {SIGNAL_WORDS_MAX} variants",
                        variants.len()
                    ));
                }
                // Dots without a word are the empty string alone, not a variant among words.
                if variants.iter().any(String::is_empty) {
                    return Err(format!("relation {relation_id}: {field} lists an empty variant"));
                }
            }
            for word in words.words() {
                if word.contains('\n') {
                    return Err(format!("relation {relation_id}: {field} is one line"));
                }
                if word.chars().count() > SIGNAL_WORD_MAX_CHARS {
                    return Err(format!(
                        "relation {relation_id}: {field} \"{word}\" is longer than {SIGNAL_WORD_MAX_CHARS} characters; it is one or two words"
                    ));
                }
            }
        }
        if let Some(hint) = &relation.hint {
            crate::hints::parse(hint).map_err(|error| format!("relation {relation_id}: {error}"))?;
            if hint.chars().count() > HINT_MAX_CHARS {
                return Err(format!(
                    "relation {relation_id}: hint is {} characters, longer than {HINT_MAX_CHARS}; it is two or three short paragraphs",
                    hint.chars().count()
                ));
            }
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
    if sequence {
        let count = spec.containers.len();
        for container in &spec.containers {
            let mut steps = 0;
            let mut above = parent_of.get(&container.id);
            while let Some(parent) = above {
                steps += 1;
                if steps > count {
                    return Err("containers are nested in a cycle".into());
                }
                above = parent_of.get(parent);
            }
        }
        // A block of steps: a container that holds relations, directly or in the blocks inside it. A fault of a
        // block is a fault of every block around it too: the deepest one is named, the one the fault is written in.
        let depth_of = |id: &String| std::iter::successors(parent_of.get(id), |parent| parent_of.get(*parent)).count();
        let mut inner_first: Vec<&SpecContainer> = spec.containers.iter().collect();
        inner_first.sort_by_key(|container| std::cmp::Reverse(depth_of(&container.id)));
        for container in &spec.containers {
            if block_steps(spec, &container.id, count).is_empty() {
                continue;
            }
            for member in &container.contains {
                // A container of nodes inside a block is a mix, named below.
                let holds_nothing = |id: &str| block_steps(spec, id, count).is_empty() && container_places(spec, id, count).is_empty();
                if container_ids.contains(member.as_str()) && holds_nothing(member) {
                    return Err(format!("container {}: block {member} is empty — a block holds relations or blocks", container.id));
                }
            }
        }
        for container in inner_first {
            let steps = block_steps(spec, &container.id, count);
            let (Some(first), Some(last)) = (steps.iter().min(), steps.iter().max()) else {
                // Neither a step nor a node: nothing to draw a frame around, as in other diagrams.
                if container_places(spec, &container.id, count).is_empty() {
                    return Err(format!("container {} is empty", container.id));
                }
                continue;
            };
            if let Some(place) = container_places(spec, &container.id, count).first() {
                return Err(format!(
                    "container {}: it holds node {} and relation {} — a container holds either nodes or relations and blocks",
                    container.id,
                    spec.nodes[*place].id,
                    spec.relation_id(steps[0])
                ));
            }
            if let Some(foreign) = (*first..*last).find(|step| !steps.contains(step)) {
                return Err(format!(
                    "container {}: its steps do not follow one another in the list of relations — {} stands between them",
                    container.id,
                    spec.relation_id(foreign)
                ));
            }
        }
        for container in &spec.containers {
            let places = container_places(spec, &container.id, spec.containers.len());
            let (first, last) = (places.iter().min(), places.iter().max());
            if let (Some(first), Some(last)) = (first, last)
                && last - first + 1 != places.len()
            {
                let between = (*first..*last).find(|place| !places.contains(place)).unwrap_or(*first);
                return Err(format!(
                    "container {}: its nodes do not stand side by side in the row — {} stands between them",
                    container.id, spec.nodes[between].id
                ));
            }
        }
    }
    Ok(())
}

/// Places in the row of the nodes of a container, nested containers included. `depth` bounds the descent: a
/// container that holds itself through its members ends it.
pub(crate) fn container_places(spec: &DiagramSpec, id: &str, depth: usize) -> Vec<usize> {
    let Some(container) = spec.containers.iter().find(|container| container.id == id) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    for member in &container.contains {
        match spec.nodes.iter().position(|node| &node.id == member) {
            Some(place) => places.push(place),
            None if depth > 0 => places.extend(container_places(spec, member, depth - 1)),
            None => {}
        }
    }
    places
}

/// Places in the list of relations of the steps of a container of a sequence, nested blocks included; none for
/// a container of nodes. A member is a relation only when it names neither a node nor a container. `depth`
/// bounds the descent as in `container_places`.
pub(crate) fn block_steps(spec: &DiagramSpec, id: &str, depth: usize) -> Vec<usize> {
    let Some(container) = spec.containers.iter().find(|container| container.id == id) else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    for member in &container.contains {
        if spec.nodes.iter().any(|node| &node.id == member) {
            continue;
        }
        if spec.containers.iter().any(|container| &container.id == member) {
            if depth > 0 {
                steps.extend(block_steps(spec, member, depth - 1));
            }
        } else {
            steps.extend(spec.relations.iter().position(|relation| relation.id.as_ref() == Some(member)));
        }
    }
    steps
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
    fn reads_a_table_and_rejects_an_empty_row() {
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"a","name":"A","table":[["id","uuid","PK"],["name"]]},{"id":"b","name":"B","table":[]}]}"#,
        );
        assert_eq!(spec.nodes[0].table[1], ["name"]);
        assert!(spec.nodes[1].table.is_empty());
        let spec: DiagramSpec =
            serde_json::from_str(r#"{"nodes":[{"id":"a","name":"A","table":[["id"],[]]}]}"#).unwrap();
        assert!(validate_spec(&spec).unwrap_err().contains("node a: row 2"));
    }

    #[test]
    fn a_broken_bold_tag_of_a_cell_names_the_node_and_the_row() {
        let error = |cell: &str| {
            let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
                "nodes": [{"id": "ship", "name": "Ship", "table": [["id"], [cell, "uuid"]]}]
            }))
            .unwrap();
            validate_spec(&spec)
        };
        assert_eq!(
            error("<b>id").unwrap_err(),
            "node ship: row 2 of the table: the cell \"<b>id\" has a <b> without a </b> after it"
        );
        assert_eq!(
            error("id</b>").unwrap_err(),
            "node ship: row 2 of the table: the cell \"id</b>\" has a </b> without a <b> before it"
        );
        assert_eq!(
            error("<b>a <b>b</b></b>").unwrap_err(),
            "node ship: row 2 of the table: the cell \"<b>a <b>b</b></b>\" has a <b> inside a <b>"
        );
        assert!(error("<b>id</b> <i>x</i> a < b").is_ok());
    }

    fn error_of(text: &str) -> String {
        let spec: DiagramSpec = serde_json::from_str(text).unwrap();
        validate_spec(&spec).unwrap_err()
    }

    #[test]
    fn kind_is_architecture_sequence_or_gantt() {
        spec_from_json(r#"{"kind":"architecture","nodes":[{"id":"a","name":"A"}]}"#);
        assert!(spec_from_json(r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"}]}"#).is_sequence());
        let gantt = r#"{"kind":"gantt","scale":[{"start":"2026-01-01","end":"2026-12-31","unit":"months"}],"nodes":[{"id":"a","name":"A","start":"2026-02-01"}]}"#;
        let gantt = spec_of(gantt.as_bytes()).unwrap();
        assert!(gantt.is_gantt() && gantt.is_direct());
        assert_eq!(gantt.nodes[0].node_type, "planned");
        assert!(error_of(r#"{"kind":"state","nodes":[{"id":"a","name":"A"}]}"#).contains("diagram kind state"));
    }

    #[test]
    fn a_loop_is_a_relation_of_a_sequence_only() {
        let relations = r#""nodes":[{"id":"a","name":"A"}],"relations":[{"from":"a","to":"a"}]"#;
        spec_from_json(&format!(r#"{{"kind":"sequence",{relations}}}"#));
        assert!(error_of(&format!("{{{relations}}}")).contains("self-loops"));
    }

    #[test]
    fn a_sequence_has_no_fans_and_no_flows() {
        let nodes = r#""kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        assert!(error_of(&format!(r#"{{{nodes},"fans":[{{"id":"f"}}]}}"#)).starts_with("fans:"));
        assert!(
            error_of(&format!(r#"{{{nodes},"flows":[{{"id":"f","kind":"row","items":["a","b"]}}]}}"#))
                .starts_with("flows:")
        );
        // The fan of a relation is refused as a field of a sequence even before it is looked up.
        let spec: DiagramSpec =
            serde_json::from_str(&format!(r#"{{{nodes},"relations":[{{"id":"x","from":"a","to":"b","fan":"f"}}]}}"#))
                .unwrap();
        let error = validate_spec(&spec).unwrap_err();
        assert!(error.contains("relation x") && error.contains("fan"), "{error}");
    }

    #[test]
    fn containers_of_a_sequence_hold_neighbours() {
        let nodes = r#""kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        spec_from_json(&format!(
            r#"{{{nodes},"containers":[{{"id":"in","contains":["b"]}},{{"id":"out","contains":["a","in"]}}]}}"#
        ));
        let error = error_of(&format!(r#"{{{nodes},"containers":[{{"id":"x","contains":["a","c"]}}]}}"#));
        assert!(error.contains("container x") && error.contains("b stands between"), "{error}");
        // The same spec of another kind is fine.
        spec_from_json(r#"{"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],"containers":[{"id":"x","contains":["a","c"]}]}"#);
    }

    #[test]
    fn a_block_holds_steps_that_follow_one_another() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}]"#;
        let relations = r#""relations":[{"id":"one","from":"a","to":"b"},{"id":"two","from":"b","to":"a"},{"from":"a","to":"a"},{"id":"four","from":"a","to":"b"},{"id":"a","from":"b","to":"a"}]"#;
        let with = |containers: &str| format!(r#"{{"kind":"sequence",{nodes},{relations},"containers":[{containers}]}}"#);
        // A block of relations and of a block; the steps of the nested block are counted.
        let spec = spec_from_json(&with(r#"{"id":"in","contains":["two"]},{"id":"out","contains":["one","in"]},{"id":"next","contains":["four"]}"#));
        assert_eq!((block_steps(&spec, "out", 3), block_steps(&spec, "in", 3)), (vec![0, 1], vec![1]));
        assert!(container_places(&spec, "out", 3).is_empty());
        // A foreign step between the steps of a block is named, by its place when it has no id.
        let error = error_of(&with(r#"{"id":"in","contains":["four"]},{"id":"out","contains":["one","two","in"]}"#));
        assert_eq!(error, "container out: its steps do not follow one another in the list of relations — r2 stands between them");
        // A relation without an id cannot be named; a node wins over a relation of the same id.
        assert!(error_of(&with(r#"{"id":"x","contains":["r2"]}"#)).starts_with("container x: unknown member r2; a member is"));
        let spec = spec_from_json(&with(r#"{"id":"x","contains":["a"]}"#));
        assert_eq!((block_steps(&spec, "x", 1), container_places(&spec, "x", 1)), (vec![], vec![0]));
        // A mix, directly and through a container inside.
        let mix = "container x: it holds node b and relation one — a container holds either nodes or relations and blocks";
        assert_eq!(error_of(&with(r#"{"id":"x","contains":["one","b"]}"#)), mix);
        assert_eq!(error_of(&with(r#"{"id":"y","contains":["b"]},{"id":"x","contains":["one","y"]}"#)), mix);
        assert_eq!(error_of(&with(r#"{"id":"y","contains":["one"]},{"id":"x","contains":["b","y"]}"#)), mix);
        // A fault inside a block is named by that block, not by the block around it.
        assert_eq!(error_of(&with(r#"{"id":"out","contains":["in"]},{"id":"in","contains":["one","b"]}"#)), mix.replace("container x", "container in"));
        assert_eq!(
            error_of(&with(r#"{"id":"out","contains":["in"]},{"id":"in","contains":["one","four"]}"#)),
            "container in: its steps do not follow one another in the list of relations — two stands between them"
        );
        // A container with nothing to frame, as in other diagrams.
        assert_eq!(error_of(&with(r#"{"id":"x","contains":[]}"#)), "container x is empty");
        assert_eq!(error_of(&with(r#"{"id":"out","contains":["b","x"]},{"id":"x","contains":[]}"#)), "container x is empty");
        // One block at most; no empty block; no cycle; one relation per id.
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one"]},{"id":"y","contains":["one","two"]}"#)),
            "one is listed in two containers: x and y"
        );
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one","y"]},{"id":"y","contains":[]}"#)),
            "container x: block y is empty — a block holds relations or blocks"
        );
        assert_eq!(
            error_of(&with(r#"{"id":"x","contains":["one","y"]},{"id":"y","contains":["x"]}"#)),
            "containers are nested in a cycle"
        );
        let twice = with(r#"{"id":"x","contains":["one"]}"#).replace(r#""id":"two""#, r#""id":"one""#);
        assert_eq!(error_of(&twice), "container x: 2 relations have the id one");
        // A spec of another kind has no blocks.
        let other = format!(r#"{{{nodes},"relations":[{{"id":"one","from":"a","to":"b"}}],"containers":[{{"id":"x","contains":["one"]}}]}}"#);
        assert_eq!(error_of(&other), "container x: relation one — blocks of relations are drawn in a sequence");
        assert_eq!(error_of(&other.replace(r#"["one"]"#, r#"["none"]"#)), "container x: unknown member none");
    }

    #[test]
    fn activations_are_a_key_of_the_style_and_marks_of_the_relations_of_a_sequence() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}]"#;
        let relations = r#""relations":[{"from":"a","to":"b","activate":true},{"id":"back","from":"b","to":"a","deactivate":false}]"#;
        let spec = spec_from_json(&format!(r#"{{"kind":"sequence","style":{{"activations":"marked"}},{nodes},{relations}}}"#));
        assert_eq!(spec.style.activations, Activations::Marked);
        assert_eq!((spec.relations[0].activate, spec.relations[0].deactivate), (Some(true), None));
        assert_eq!((spec.relations[1].activate, spec.relations[1].deactivate), (None, Some(false)));
        // The default is not written back: the style of a spec that does not name the key stays as it was.
        let plain = spec_from_json(&format!(r#"{{"kind":"sequence",{nodes}}}"#));
        assert_eq!(plain.style.activations, Activations::Auto);
        assert_eq!(serde_json::to_string(&plain.style).unwrap(), "{}");
        assert_eq!(serde_json::to_string(&spec.style).unwrap(), r#"{"activations":"marked"}"#);
        // An unknown value names the key and what it takes.
        let unknown = serde_json::from_str::<DiagramSpec>(&format!(r#"{{"kind":"sequence","style":{{"activations":"on"}},{nodes}}}"#));
        assert!(unknown.unwrap_err().to_string().starts_with(r#"style.activations "on": it is "auto", "marked" or "off""#));
        // A spec of another kind draws no activations: the key and the marks are refused, each by its name.
        assert_eq!(error_of(&format!(r#"{{"style":{{"activations":"off"}},{nodes}}}"#)), "style.activations: activations are drawn in a sequence");
        assert_eq!(error_of(&format!("{{{nodes},{relations}}}")), "relation r0: activate — activations are drawn in a sequence");
        let second = relations.replace(r#","activate":true"#, "");
        assert_eq!(error_of(&format!("{{{nodes},{second}}}")), "relation back: deactivate — activations are drawn in a sequence");
        spec_from_json(&format!(r#"{{"style":{{"activations":"auto"}},{nodes}}}"#));
    }

    #[test]
    fn the_keys_of_the_style_are_single_words_and_the_old_ones_say_what_took_their_place() {
        let nodes = r#""nodes":[{"id":"a","name":"A"}]"#;
        let spec = spec_from_json(&format!(r#"{{"style":{{"animation":"on","face":"lit","shadow":"on"}},{nodes}}}"#));
        assert_eq!((spec.style.animation, spec.style.face, spec.style.shadow), (Switch::On, Face::Lit, Switch::On));
        assert_eq!(serde_json::to_string(&spec.style).unwrap(), r#"{"animation":"on","face":"lit","shadow":"on"}"#);
        let plain = spec_from_json(&format!("{{{nodes}}}"));
        assert_eq!((plain.style.animation, plain.style.face, plain.style.shadow), (Switch::Off, Face::Plain, Switch::Off));
        let error = |style: &str| serde_json::from_str::<DiagramSpec>(&format!(r#"{{"style":{{{style}}},{nodes}}}"#)).unwrap_err().to_string();
        assert!(error(r#""signal_animation":"on""#).starts_with("style.signal_animation is now style.animation"));
        assert!(error(r#""node_shadow":"on""#).starts_with("style.node_shadow is now style.shadow"));
        assert!(error(r#""hint_animation":"off""#).starts_with("style.hint_animation is gone: a hint always appears with motion, its mark does not pulse"));
        assert!(error(r#""face":"bright""#).contains("unknown variant `bright`"));
        assert!(error(r#""motion":"on""#).contains("unknown field `motion`"));
    }

    #[test]
    fn a_corner_is_auto_empty_or_a_hex_colour() {
        for corner in ["auto", "empty", "#e11", "#E11D48"] {
            spec_from_json(&format!(r#"{{"nodes":[{{"id":"a","name":"A","corner":"{corner}"}}]}}"#));
        }
        for corner in ["full", "#12", "#e11d4", "e11d48", "#e11d4g"] {
            let error = error_of(&format!(r#"{{"nodes":[{{"id":"a","name":"A","corner":"{corner}"}}]}}"#));
            assert_eq!(error, format!("node a: corner {corner}: auto, empty or a hex colour #rgb or #rrggbb"));
        }
    }

    #[test]
    fn a_node_takes_a_volume_and_nothing_else_in_its_style() {
        let node = |style: &str| format!(r#"{{"nodes":[{{"id":"a","name":"A","style":{{{style}}}}}]}}"#);
        assert_eq!(spec_from_json(r#"{"nodes":[{"id":"a","name":"A"}]}"#).nodes[0].style.volume, Volume::Flat);
        for (word, volume) in [("flat", Volume::Flat), ("thin", Volume::Thin), ("thick", Volume::Thick), ("stack", Volume::Stack)] {
            assert_eq!(spec_from_json(&node(&format!(r#""volume":"{word}""#))).nodes[0].style.volume, volume);
        }
        let error = |style: &str| serde_json::from_str::<DiagramSpec>(&node(style)).unwrap_err().to_string();
        assert!(error(r#""volume":"pile""#).starts_with(r#"style.volume "pile": it is "flat", "thin", "thick" or "stack""#));
        assert!(error(r#""depth":"thin""#).starts_with("unknown field `depth`, expected `volume`"));
    }

    #[test]
    fn ignores_unknown_fields() {
        spec_from_json(
            r#"{"title":"T","parent":{"doc":"x"},"nodes":[{"id":"a","name":"A","link":"x"}]}"#,
        );
    }
}
