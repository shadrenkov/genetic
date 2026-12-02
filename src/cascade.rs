//! Types as cascading styles: a type is a named set of attribute values, itself typed by other types; an element
//! takes the values of its types and its own win.
//!
//! The cascade is resolved once, on the JSON of a spec, before anything else reads it: every element gets the
//! winning value of each attribute of its kind, so the checks, the search and the drawing read the spec as if the
//! author had written every value on the element. Three layers give the types — the engine's `node.types.toml`, the
//! project's `genetic.toml`, the spec's `types` — kept raw in a book: a later layer changes only the fields it names,
//! and a type's own types are looked up only when an element asks, after every layer is merged.
//!
//! The drawing stays keyed by type: its colours, its mark, its legend item and the look of its lines are read from
//! the type an element names. An element whose look differs from that of its last type — its own colours, a list of
//! types, its own heads — gets a type of its own, `<last type>__<n>`, made by the cascade and drawn as any other.
//! A spec that sets no look on its elements makes none, so it draws as before.

use crate::settings::NodeTypeStyle;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

type NodeTypes = BTreeMap<String, NodeTypeStyle>;

/// Between the name of a type and the number of a look of it: a type made by the cascade. Reserved in type ids.
pub const ANONYMOUS_SEPARATOR: &str = "__";
/// The value that removes the value laid so far: the next source, or the default, applies. `null` in JSON too.
pub const RESET: &str = "unset";

/// The kinds of elements that take a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Node,
    Child,
    Container,
    Relation,
    Band,
    Tag,
    Fan,
    Flow,
}

use Kind::{Band, Child, Container, Fan, Flow, Node, Relation, Tag};

const BOXES: &[Kind] = &[Node, Child, Container, Band];
const LOOKED: &[Kind] = &[Node, Child, Container, Relation, Band];
/// The kinds that take a shape: a node and a container.
const SHAPED: &[Kind] = &[Node, Container];
/// The fields of a shape (`shapes.rs`).
const SHAPE_FIELDS: [&str; 3] = ["shape", "padding", "text"];

/// An attribute: its name, the kinds that have it, and the kinds for which it is a part of the look — kept in the
/// type the element names, not written into the element.
pub struct Attribute {
    pub name: &'static str,
    pub kinds: &'static [Kind],
    pub look: &'static [Kind],
}

const fn attribute(name: &'static str, kinds: &'static [Kind], look: &'static [Kind]) -> Attribute {
    Attribute { name, kinds, look }
}

/// Every attribute of every kind: the one list of the code and of the author guide. The look comes first, in the
/// order the error of an unknown field lists it.
pub const ATTRIBUTES: &[Attribute] = &[
    attribute("legend", LOOKED, LOOKED),
    attribute("order", LOOKED, LOOKED),
    attribute("icon", BOXES, BOXES),
    attribute("light", LOOKED, LOOKED),
    attribute("dark", LOOKED, LOOKED),
    attribute("color", &[Relation, Tag], &[Relation]),
    attribute("color_dark", &[Relation], &[Relation]),
    attribute("width", &[Relation], &[Relation]),
    attribute("line", &[Node, Child, Container, Relation, Band], &[Node, Relation]),
    attribute("start", &[Node, Relation], &[Relation]),
    attribute("end", &[Node, Relation], &[Relation]),
    attribute("band", &[Relation], &[Relation]),
    attribute("shape", SHAPED, SHAPED),
    attribute("padding", SHAPED, SHAPED),
    attribute("text", &[Node], &[Node]),
    attribute("css", LOOKED, LOOKED),
    attribute("id", &[Node, Container, Relation, Band, Tag, Fan, Flow], &[]),
    attribute("name", &[Node, Child], &[]),
    attribute("label", &[Container, Relation, Band, Tag, Fan], &[]),
    attribute("description", &[Node, Child, Container, Band, Tag], &[]),
    attribute("technology", &[Node, Relation, Fan], &[]),
    attribute("brand", &[Node, Child], &[]),
    attribute("picture", &[Node, Container, Band, Tag], &[]),
    attribute("table", &[Node], &[]),
    attribute("children", &[Node], &[]),
    attribute("tags", &[Node, Container], &[]),
    attribute("href", &[Node, Child, Container, Relation, Band], &[]),
    attribute("hint", &[Node, Child, Container, Relation, Band, Tag], &[]),
    attribute("corner", &[Node, Child], &[]),
    attribute("style", &[Node], &[]),
    attribute("row", &[Node, Container], &[]),
    attribute("column", &[Node, Container], &[]),
    attribute("progress", &[Node], &[]),
    attribute("from", &[Relation], &[]),
    attribute("to", &[Relation], &[]),
    attribute("role", &[Relation], &[]),
    attribute("fan", &[Relation], &[]),
    attribute("signal", &[Relation], &[]),
    attribute("reply", &[Relation], &[]),
    attribute("activate", &[Relation], &[]),
    attribute("deactivate", &[Relation], &[]),
    attribute("contains", &[Container], &[]),
    attribute("kind", &[Flow], &[]),
    attribute("items", &[Flow], &[]),
];

/// The fields of a node that are the days of a Gantt work: a node takes them from a type only in a Gantt chart, where
/// a node has days; elsewhere `start` and `end` of a type are the heads of its relations.
const GANTT_FIELDS: [&str; 3] = ["start", "end", "progress"];

/// The fields whose objects merge key by key along the cascade; the rest are replaced whole.
const OBJECT_FIELDS: [&str; 3] = ["light", "dark", "style"];
/// The field whose declarations join along the cascade.
const CSS_FIELD: &str = "css";
/// The field of a type and an element that names its types.
const TYPE_FIELD: &str = "type";
/// The fields of a type with a relation look: a relation whose types set one joins the legend with its line.
const RELATION_LOOK: [&str; 7] = ["color", "color_dark", "width", "line", "start", "end", "band"];
/// The field a node or a child carries a logo in that an older spec names by `icon`.
const LOGO_FIELD: &str = "_logo";
/// The field a work of a Gantt chart carries its status in when its type is made of a status.
const STATUS_FIELD: &str = "_status";
/// The field an element carries the types it is made of in, for the classes `type-<id>` of its picture.
const TYPES_FIELD: &str = "_types";
/// The default type of a node, and of a node of a Gantt chart.
const NODE_DEFAULT: &str = "backend";
/// The extension of a type's mark: an `icon` of a node or a child without it names a logo.
const ICON_EXTENSION: &str = ".svg";
const GANTT_DEFAULT: &str = "planned";

fn attribute_of(name: &str) -> Option<&'static Attribute> {
    ATTRIBUTES.iter().find(|attribute| attribute.name == name)
}

/// The attribute a kind has; `start`, `end` and `progress` of a node only in a Gantt chart.
fn has(kind: Kind, name: &str, gantt: bool) -> bool {
    if kind == Node && GANTT_FIELDS.contains(&name) && !gantt {
        return false;
    }
    attribute_of(name).is_some_and(|attribute| attribute.kinds.contains(&kind))
}

fn is_look(kind: Kind, name: &str) -> bool {
    attribute_of(name).is_some_and(|attribute| attribute.look.contains(&kind))
}

/// Where a value came from: the error notes name the types of an element that took values from types.
#[derive(Debug, Clone, PartialEq)]
pub enum Origin {
    /// The element itself.
    Element,
    /// A type.
    Type,
    /// A type of the engine's own layer, `node.types.toml`: the first a book takes.
    Engine,
}

/// A value with its origin.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub value: Value,
    pub origin: Origin,
}

pub type Fields = BTreeMap<String, Field>;

fn is_reset(value: &Value) -> bool {
    value.is_null() || value.as_str() == Some(RESET)
}

/// Lays `value` over the field `name` of `fields`. A reset removes the field — or, kept in a book, is kept as `null`
/// so that it removes the value of a base when the type is resolved. Objects merge key by key, `css` joins when
/// `join` asks for it, the rest is replaced.
fn lay(fields: &mut Fields, name: &str, value: &Value, origin: &Origin, keep_resets: bool, join: bool) {
    if is_reset(value) {
        if keep_resets {
            fields.insert(name.to_string(), Field { value: Value::Null, origin: origin.clone() });
        } else {
            fields.remove(name);
        }
        return;
    }
    if let (true, Value::Object(given)) = (OBJECT_FIELDS.contains(&name), value)
        && let Some(Field { value: Value::Object(laid), origin: laid_origin }) = fields.get_mut(name)
    {
        for (key, item) in given {
            if is_reset(item) && !keep_resets {
                laid.shift_remove(key);
            } else {
                laid.insert(key.clone(), if is_reset(item) { Value::Null } else { item.clone() });
            }
        }
        *laid_origin = origin.clone();
        return;
    }
    if let (true, Value::String(given), Some(Field { value: Value::String(laid), .. })) =
        (join && name == CSS_FIELD, value, fields.get(name))
    {
        let joined = format!("{}; {}", laid.trim().trim_end_matches(';').trim_end(), given.trim());
        fields.insert(name.to_string(), Field { value: Value::String(joined), origin: origin.clone() });
        return;
    }
    let mut value = value.clone();
    if let (false, Value::Object(object)) = (keep_resets, &mut value) {
        object.retain(|_, item| !is_reset(item));
    }
    fields.insert(name.to_string(), Field { value, origin: origin.clone() });
}

/// Lays a resolved field over `fields`, keeping its origin: a `null` — a reset kept by a book — removes.
fn lay_field(fields: &mut Fields, name: &str, field: &Field) {
    if field.value.is_null() {
        fields.remove(name);
        return;
    }
    if let (true, Value::Object(given), Some(Field { value: Value::Object(laid), origin })) =
        (OBJECT_FIELDS.contains(&name), &field.value, fields.get_mut(name))
    {
        for (key, item) in given {
            if item.is_null() {
                laid.shift_remove(key);
            } else {
                laid.insert(key.clone(), item.clone());
            }
        }
        *origin = field.origin.clone();
        return;
    }
    if name == CSS_FIELD && fields.contains_key(name) {
        lay(fields, name, &field.value, &field.origin, false, true);
        return;
    }
    let mut field = field.clone();
    if let Value::Object(object) = &mut field.value {
        object.retain(|_, item| !item.is_null());
    }
    fields.insert(name.to_string(), field);
}

/// CSS declarations `property: value; …` that stay inside the element: no selector, rule or at-rule, no address
/// but `data:`, nothing that runs. `owner` names the type or the element in the error.
pub(crate) fn check_css(owner: &str, css: &str) -> Result<(), String> {
    let refuse = |what: &str| Err(format!("{owner}: css: {what} is not allowed; write declarations \"property: value\""));
    let lower = css.to_ascii_lowercase();
    for word in ["expression(", "javascript:", "@import"] {
        if lower.contains(word) {
            return refuse(word);
        }
    }
    // Outside quotes: the characters that start a rule, an at-rule, markup or an escape.
    let mut quote: Option<char> = None;
    let mut outside = String::new();
    for character in css.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None => {
                if "{}@<>\\".contains(character) {
                    return refuse(&format!("\"{character}\""));
                }
                outside.push(character);
            }
        }
    }
    if quote.is_some() {
        return refuse("an open quote");
    }
    // An address, quoted or not: only a `data:` one, which reaches nothing outside the picture.
    for (at, _) in css.to_ascii_lowercase().match_indices("url(") {
        let address = css[at + "url(".len()..].trim_start().trim_start_matches(['"', '\'']).to_ascii_lowercase();
        if !address.starts_with("data:") {
            return refuse("an address other than data:");
        }
    }
    for declaration in outside.split(';').map(str::trim).filter(|declaration| !declaration.is_empty()) {
        let Some((property, _)) = declaration.split_once(':') else {
            return refuse(&format!("\"{declaration}\" without \":\""));
        };
        let property = property.trim();
        if property.is_empty() || !property.chars().all(|character| character.is_ascii_lowercase() || character == '-') {
            return refuse(&format!("the property \"{property}\""));
        }
    }
    Ok(())
}

/// The names of `type`: one id or a list; a type met twice applies at its last place.
fn names(value: Option<&Value>) -> Vec<String> {
    let listed: Vec<String> = match value {
        Some(Value::String(id)) => vec![id.clone()],
        Some(Value::Array(ids)) => ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    let mut kept: Vec<String> = Vec::new();
    for (index, id) in listed.iter().enumerate() {
        if !listed[index + 1..].contains(id) {
            kept.push(id.clone());
        }
    }
    kept
}

/// The types of the three layers, merged field by field.
#[derive(Debug, Clone, Default)]
pub struct Book {
    /// Every type by its id, the fields as the layers set them, resets kept as `null`.
    types: BTreeMap<String, Fields>,
    /// The ids in the order the layers first give them.
    order: Vec<String>,
    /// The legend place of a type a layer after the first adds: after every type known before that layer, in the
    /// order of the layer.
    default_order: BTreeMap<String, i64>,
}

/// An id is letters, digits, `-` and `_`, without the separator of the types the cascade makes.
fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_') {
        return Err(format!("type \"{id}\": an id is letters, digits, - and _"));
    }
    if id.contains(ANONYMOUS_SEPARATOR) {
        return Err(format!("type \"{id}\": \"{ANONYMOUS_SEPARATOR}\" is reserved"));
    }
    Ok(())
}

/// Every field a type names is an attribute of some kind, or its own types.
pub(crate) fn check_fields(id: &str, fields: &Map<String, Value>, source: &str) -> Result<(), String> {
    if fields.contains_key("icon_svg") {
        return Err(format!("type \"{id}\": a type names its icon by \"icon\", a file beside {source}"));
    }
    if let Some(field) = fields.keys().find(|field| *field != TYPE_FIELD && attribute_of(field).is_none()) {
        let known: Vec<&str> = ATTRIBUTES.iter().map(|attribute| attribute.name).collect();
        return Err(format!("type \"{id}\": unknown field \"{field}\"; fields: {}, type", known.join(", ")));
    }
    // A shape is read where it is written, so its error names the file of the layer.
    if SHAPE_FIELDS.iter().any(|name| fields.contains_key(*name)) {
        let own = |name: &str| fields.get(name).filter(|value| !is_reset(value));
        crate::shapes::resolve(own("shape"), own("padding"), own("text")).map_err(|error| format!("type \"{id}\": {error}"))?;
    }
    match fields.get(TYPE_FIELD) {
        None | Some(Value::String(_)) => Ok(()),
        Some(Value::Array(ids)) if ids.iter().all(Value::is_string) => Ok(()),
        Some(_) => Err(format!("type \"{id}\": \"type\" is a type id or a list of them")),
    }
}

impl Book {
    /// Lays a layer over the book: a known id takes the fields named, a new id is a type of its own. `source` names
    /// the file in errors. An `icon` path is joined to `folder`, the folder of that file, when one is given.
    pub fn push(&mut self, source: &str, given: &Map<String, Value>, folder: Option<&Path>) -> Result<(), String> {
        let first = self.types.is_empty();
        let next_order = self
            .types
            .iter()
            .filter_map(|(id, fields)| fields.get("order").and_then(|field| field.value.as_i64()).or_else(|| self.default_order.get(id).copied()))
            .max()
            .unwrap_or(0)
            + 1;
        let mut added = 0;
        for (id, value) in given {
            check_id(id)?;
            let Value::Object(fields) = value else {
                return Err(format!("type \"{id}\": a type is an object of fields"));
            };
            check_fields(id, fields, source)?;
            if let Some(Value::String(css)) = fields.get(CSS_FIELD) {
                check_css(&format!("type \"{id}\""), css)?;
            }
            if !self.types.contains_key(id) {
                self.order.push(id.clone());
                if !first {
                    self.default_order.insert(id.clone(), next_order + added);
                    added += 1;
                }
            }
            let laid = self.types.entry(id.clone()).or_default();
            for (name, item) in fields {
                let item = match (name.as_str(), item, folder) {
                    ("icon", Value::String(icon), Some(folder)) if !icon.is_empty() => Value::String(folder.join(icon).to_string_lossy().into_owned()),
                    _ => item.clone(),
                };
                lay(laid, name, &item, if first { &Origin::Engine } else { &Origin::Type }, true, false);
            }
        }
        Ok(())
    }

    /// The book with the spec's `types` laid over it.
    pub fn with_spec(&self, spec: &Value, folder: Option<&Path>) -> Result<Book, String> {
        let mut book = self.clone();
        if let Some(Value::Object(types)) = spec.get("types") {
            book.push("the spec", types, folder)?;
        }
        Ok(book)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.types.contains_key(id)
    }

    /// Every field of a type: its types folded left, each with its own types, then its own fields.
    pub fn resolve(&self, id: &str) -> Result<Fields, String> {
        self.resolve_in(id, &mut Vec::new())
    }

    fn resolve_in(&self, id: &str, chain: &mut Vec<String>) -> Result<Fields, String> {
        if let Some(start) = chain.iter().position(|seen| seen == id) {
            let circle: Vec<&str> = chain[start..].iter().map(String::as_str).chain([id]).collect();
            return Err(format!("type \"{id}\": circular chain {}", circle.join(" → ")));
        }
        let own = &self.types[id];
        chain.push(id.to_string());
        let mut fields = Fields::new();
        for base in names(own.get(TYPE_FIELD).map(|field| &field.value)) {
            if !self.contains(&base) {
                return Err(format!("type \"{id}\": unknown type \"{base}\""));
            }
            for (name, field) in &self.resolve_in(&base, chain)? {
                lay_field(&mut fields, name, field);
            }
        }
        for (name, field) in own.iter().filter(|(name, _)| *name != TYPE_FIELD) {
            lay_field(&mut fields, name, field);
        }
        chain.pop();
        Ok(fields)
    }

    /// A type and the types it is made of, the last of each list, up to a type that names none.
    pub fn chain(&self, id: &str) -> Vec<String> {
        let mut chain = vec![id.to_string()];
        while let Some(base) = self.types.get(chain.last().unwrap()).and_then(|own| own.get(TYPE_FIELD)).and_then(|field| names(Some(&field.value)).pop()) {
            if chain.contains(&base) || !self.contains(&base) {
                break;
            }
            chain.push(base);
        }
        chain
    }

    /// The types an element of `types` is made of: each type it names, the last first, then the types that type is
    /// made of, each type once. A type no layer defines is left out.
    pub fn lineage(&self, types: &[String]) -> Vec<String> {
        let mut lineage = Vec::new();
        for id in types.iter().rev() {
            self.lineage_of(id, &mut lineage);
        }
        lineage
    }

    fn lineage_of(&self, id: &str, lineage: &mut Vec<String>) {
        if !self.contains(id) || lineage.iter().any(|seen| seen == id) {
            return;
        }
        lineage.push(id.to_string());
        for base in names(self.types[id].get(TYPE_FIELD).map(|field| &field.value)).iter().rev() {
            self.lineage_of(base, lineage);
        }
    }

    /// The fields a type takes where it sets none: its place in the legend, no legend label and no icon, the
    /// colours of the default type of a node.
    fn defaults(&self, id: &str) -> Result<Map<String, Value>, String> {
        let mut defaults = Map::new();
        defaults.insert("order".into(), Value::from(self.default_order.get(id).copied().unwrap_or(0)));
        defaults.insert("legend".into(), Value::from(""));
        defaults.insert("icon".into(), Value::from(""));
        if self.contains(NODE_DEFAULT) {
            let node = self.resolve(NODE_DEFAULT)?;
            for theme in ["light", "dark"] {
                if let Some(field) = node.get(theme) {
                    defaults.insert(theme.into(), field.value.clone());
                }
            }
        }
        Ok(defaults)
    }

    /// The node types the picture draws: every type of the book, and the types the cascade made for the looks of
    /// elements. Each relation look is checked against the catalogue of heads.
    pub fn node_types(&self, made: &[Made]) -> Result<NodeTypes, String> {
        let mut icons = BTreeMap::new();
        let mut types = NodeTypes::new();
        for id in &self.order {
            let fields = self.resolve(id)?;
            let style = NodeTypeStyle { lineage: self.lineage(std::slice::from_ref(id)), ..self.style(id, id, &fields, &mut icons)? };
            types.insert(id.clone(), style);
        }
        for made in made {
            let style = NodeTypeStyle { lineage: self.lineage(std::slice::from_ref(&made.base)), ..self.style(&made.id, &made.base, &made.look, &mut icons)? };
            types.insert(made.id.clone(), style);
        }
        for (id, style) in &types {
            if let Some(look) = style.relation() {
                crate::looks::check_look(id, look)?;
            }
        }
        Ok(types)
    }

    /// The drawn style of type `id`: its look over the defaults of `base`, its icon read from its file.
    fn style(&self, id: &str, base: &str, fields: &Fields, icons: &mut BTreeMap<String, String>) -> Result<NodeTypeStyle, String> {
        let mut object = self.defaults(base)?;
        for (name, field) in fields.iter().filter(|(name, _)| attribute_of(name).is_some_and(|attribute| !attribute.look.is_empty())) {
            match (OBJECT_FIELDS.contains(&name.as_str()), object.get_mut(name.as_str()), &field.value) {
                (true, Some(Value::Object(laid)), Value::Object(given)) => {
                    for (key, item) in given {
                        laid.insert(key.clone(), item.clone());
                    }
                }
                _ => {
                    object.insert(name.clone(), field.value.clone());
                }
            }
        }
        if object.get("legend") == Some(&Value::Bool(false)) {
            object.insert("legend".into(), Value::from(""));
        }
        let mut style: NodeTypeStyle = serde_json::from_value(Value::Object(object)).map_err(|error| format!("type \"{id}\": {error}"))?;
        // An icon an author names — in a type of the project or the spec, or on the element — and not the engine's.
        style.icon_named = fields.get("icon").is_some_and(|field| field.origin != Origin::Engine && field.value.as_str().is_some_and(|icon| !icon.is_empty()));
        style.resolved_shape().map_err(|error| format!("type \"{id}\": {error}"))?;
        if !style.icon.is_empty() {
            if let Some(markup) = icons.get(&style.icon) {
                style.icon_svg = markup.clone();
            } else {
                let file = Path::new(&style.icon);
                let text = std::fs::read_to_string(file).map_err(|error| format!("type \"{id}\": icon {}: {error}", file.display()))?;
                let markup = crate::project::svg_content(&text).ok_or_else(|| format!("type \"{id}\": icon {}: no <svg>…</svg> markup", file.display()))?;
                icons.insert(style.icon.clone(), markup.to_string());
                style.icon_svg = markup.to_string();
            }
        }
        Ok(style)
    }
}

/// A type the cascade made for the look of elements that differs from the look of their last type.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub id: String,
    /// The last type the elements name: the defaults the made type falls back on.
    pub base: String,
    pub look: Fields,
}

/// One element after the cascade: how it is named in messages, its kind, the types it names, and every value it
/// took with its origin.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub element: String,
    pub kind: Kind,
    pub types: Vec<String>,
    pub fields: Fields,
}

/// What the cascade made of a spec.
#[derive(Debug, Clone, Default)]
pub struct Cascade {
    /// The types made for looks, in the order of first use.
    pub made: Vec<Made>,
    pub elements: Vec<Resolved>,
    /// The ids of the types some element reaches through its chain.
    pub used: std::collections::BTreeSet<String>,
    pub advice: Vec<String>,
    /// The fields of a shape written on an element that takes none: a relation, a band, a tag, a fan, a flow.
    pub left_out: Vec<String>,
}

impl Cascade {
    /// An error of the checks of the resolved spec, with a note of the types an element took values from when the
    /// error names such an element: `(values from types pg-replica → postgres → database)`.
    pub fn noted(&self, error: String, book: &Book) -> String {
        let named = |resolved: &&Resolved| {
            let name = resolved.element.split(", child").next().unwrap_or_default();
            error.strip_prefix(name).is_some_and(|rest| rest.starts_with([':', ' ']) || rest.is_empty())
        };
        let typed = |resolved: &&Resolved| resolved.fields.iter().any(|(name, field)| field.origin != Origin::Element && !is_look(resolved.kind, name));
        // Two elements may share a name, as two nodes of one id do: the one that took values from types is meant.
        let Some(resolved) = self.elements.iter().filter(named).filter(typed).max_by_key(|resolved| resolved.element.len()) else { return error };
        let chains: Vec<String> = resolved.types.iter().map(|id| book.chain(id).join(" → ")).collect();
        format!("{error} (values from types {})", chains.join(", "))
    }
}

/// The table of every attribute and the kinds of elements that have it, as the author guide prints it: ✓ — the kind has
/// it; `look` — it is a part of the look of the kind, kept in the type the element draws as.
pub fn attributes_table() -> String {
    let kinds = [(Node, "node"), (Child, "child"), (Container, "container"), (Relation, "relation"), (Band, "band"), (Tag, "tag"), (Fan, "fan"), (Flow, "flow")];
    let mut text = String::from("| Attribute |");
    for (_, name) in kinds {
        text.push_str(&format!(" {name} |"));
    }
    text.push_str("\n| --- |");
    text.push_str(&" --- |".repeat(kinds.len()));
    text.push('\n');
    let rows = ATTRIBUTES.iter().map(|attribute| (attribute.name, attribute.kinds, attribute.look)).chain([(TYPE_FIELD, &[Node, Child, Container, Relation, Band, Tag, Fan, Flow][..], &[][..])]);
    for (name, has, look) in rows {
        text.push_str(&format!("| `{name}` |"));
        for (kind, _) in kinds {
            let mark = match (has.contains(&kind), look.contains(&kind)) {
                (true, true) => " look |",
                (true, false) => " ✓ |",
                _ => " |",
            };
            text.push_str(mark);
        }
        text.push('\n');
    }
    text
}

/// The cascade over a spec: `value` is rewritten in place, every element carrying the winning values of its kind.
/// `book` holds the layers before the spec; the spec's `types` are laid over it, their icons read from `folder`.
/// Returns the book with the spec's types, and what the cascade made.
pub fn resolve_spec(value: &mut Value, book: &Book, folder: Option<&Path>) -> Result<(Book, Cascade), String> {
    let book = book.with_spec(value, folder)?;
    let kind = value.get("kind").and_then(Value::as_str);
    let mut pass = Pass { book: &book, cascade: Cascade::default(), gantt: kind == Some("gantt"), sequence: kind == Some("sequence"), look_only: false, folder };
    let Some(spec) = value.as_object_mut() else { return Ok((book.clone(), pass.cascade)) };
    let default = if pass.gantt { GANTT_DEFAULT } else { NODE_DEFAULT };
    // The types each node names, before nodes are rewritten: a relation without a type takes them.
    let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(Value::Array(nodes)) = spec.get("nodes") {
        for node in nodes {
            let id = node.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let types = names(node.get(TYPE_FIELD));
            named.insert(id, if types.is_empty() { vec![default.to_string()] } else { types });
        }
    }
    let mut drawn: BTreeMap<String, String> = BTreeMap::new();
    if let Some(Value::Array(nodes)) = spec.get_mut("nodes") {
        for node in nodes.iter_mut().filter_map(Value::as_object_mut) {
            let id = node.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let types = named.get(&id).cloned().unwrap_or_default();
            let written = pass.element(Node, format!("node {id}"), node, types, true)?;
            drawn.insert(id.clone(), written.unwrap_or_default());
            if let Some(Value::Array(children)) = node.get_mut("children") {
                for child in children.iter_mut().filter_map(Value::as_object_mut) {
                    let name = child.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                    let types = names(child.get(TYPE_FIELD));
                    pass.element(Child, format!("node {id}, child \"{name}\""), child, types, false)?;
                }
            }
        }
    }
    if let Some(Value::Array(containers)) = spec.get_mut("containers") {
        for container in containers.iter_mut().filter_map(Value::as_object_mut) {
            let id = container.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let types = names(container.get(TYPE_FIELD));
            pass.element(Container, format!("container {id}"), container, types, false)?;
        }
    }
    if let Some(Value::Array(relations)) = spec.get_mut("relations") {
        for relation in relations.iter_mut().filter_map(Value::as_object_mut) {
            let from = relation.get("from").and_then(Value::as_str).unwrap_or_default().to_string();
            let to = relation.get("to").and_then(Value::as_str).unwrap_or_default().to_string();
            let own = names(relation.get(TYPE_FIELD));
            let element = format!("relation {from} → {to}");
            if own.is_empty() {
                let types = named.get(&from).cloned().unwrap_or_default();
                let last = types.last().cloned();
                // From its source a relation takes the look of its line alone, as it always has: not the brand, the
                // technology or the texts of the source's types.
                pass.look_only = true;
                let written = pass.element(Relation, element, relation, types, false);
                pass.look_only = false;
                let written = written?;
                // The source drawn under a type of its own: the relation names the type the source names.
                if written.is_none() && last.is_some() && drawn.get(&from) != last.as_ref() && last.as_ref().is_some_and(|last| book.contains(last)) {
                    relation.insert(TYPE_FIELD.into(), Value::from(last.unwrap()));
                }
            } else {
                pass.element(Relation, element, relation, own, true)?;
            }
        }
    }
    if let Some(Value::Object(grid)) = spec.get_mut("grid") {
        for (dimension, list) in [("row", "rows"), ("column", "columns"), ("area", "areas")] {
            if let Some(Value::Array(bands)) = grid.get_mut(list) {
                for band in bands.iter_mut().filter_map(Value::as_object_mut) {
                    let id = band.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let types = names(band.get(TYPE_FIELD));
                    pass.element(Band, format!("{dimension} {id}"), band, types, false)?;
                }
            }
        }
    }
    for (kind, list, word) in [(Tag, "tags", "tag"), (Fan, "fans", "fan"), (Flow, "flows", "flow")] {
        if let Some(Value::Array(elements)) = spec.get_mut(list) {
            for element in elements.iter_mut().filter_map(Value::as_object_mut) {
                let id = element.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let types = names(element.get(TYPE_FIELD));
                pass.element(kind, format!("{word} {id}"), element, types, false)?;
                element.shift_remove(TYPE_FIELD);
            }
        }
    }
    let cascade = pass.cascade;
    Ok((book.clone(), cascade))
}

struct Pass<'a> {
    book: &'a Book,
    cascade: Cascade,
    gantt: bool,
    /// The spec is a sequence: its blocks draw no shape.
    sequence: bool,
    /// The element takes only the look of its types: a relation named by the types of its source.
    look_only: bool,
    /// The folder of the spec: an element's own `icon` starts there.
    folder: Option<&'a Path>,
}

impl Pass<'_> {
    /// Resolves one element. `types` are the types it names, or the default of its kind; `explicit` — its `type` is
    /// written back even when it names its last type, as a node always has one. Returns the type it is drawn as when
    /// it names one, or none when it keeps no `type` field.
    fn element(&mut self, kind: Kind, element: String, object: &mut Map<String, Value>, types: Vec<String>, explicit: bool) -> Result<Option<String>, String> {
        // A logo named by `icon`, as before `brand` took file names: kept for the element, out of its look.
        let logo = match object.get("icon") {
            Some(Value::String(icon)) if matches!(kind, Node | Child) && !icon.ends_with(ICON_EXTENSION) => object.shift_remove("icon"),
            _ => None,
        };
        if let Some(logo) = &logo {
            let value = logo.as_str().unwrap_or_default();
            self.cascade.advice.push(format!("{element}: \"icon\" names a logo — write \"brand\": \"{value}\""));
        }
        let result = self.resolved_element(kind, element, object, types, explicit);
        if let Some(logo) = logo {
            object.insert(LOGO_FIELD.into(), logo);
        }
        result
    }

    fn resolved_element(&mut self, kind: Kind, element: String, object: &mut Map<String, Value>, types: Vec<String>, explicit: bool) -> Result<Option<String>, String> {
        let gantt = self.gantt;
        // A type no layer defines is left to the checks of the spec, which name the element and the known types.
        if let Some(unknown) = types.iter().find(|id| !self.book.contains(id)) {
            object.insert(TYPE_FIELD.into(), Value::from(unknown.clone()));
            return Ok(Some(unknown.clone()));
        }
        let mut chain = Fields::new();
        for id in &types {
            for (name, field) in &self.book.resolve(id)? {
                lay_field(&mut chain, name, field);
            }
            self.mark_used(id)?;
        }
        // The values of the element's kind: the chain, then its own values.
        let look_only = self.look_only;
        if let Some(Value::String(css)) = object.get(CSS_FIELD) {
            check_css(&element, css)?;
        }
        if let (Some(folder), Some(Value::String(icon))) = (self.folder, object.get("icon"))
            && !icon.is_empty()
        {
            let icon = folder.join(icon).to_string_lossy().into_owned();
            object.insert("icon".into(), Value::from(icon));
        }
        let drawn_without = match kind {
            Relation | Band | Tag | Fan | Flow => Some("takes"),
            Node | Container if gantt => Some("a Gantt chart draws"),
            Container if self.sequence => Some("a block of a sequence takes"),
            _ => None,
        };
        if let Some(says) = drawn_without {
            for name in SHAPE_FIELDS.iter().filter(|name| object.contains_key(**name)) {
                self.cascade.left_out.push(format!("{element}: {says} no {name}; left out"));
            }
        }
        if SHAPE_FIELDS.iter().any(|name| has(kind, name, gantt) && object.contains_key(*name)) {
            let own = |name: &str| object.get(name).filter(|value| !is_reset(value));
            crate::shapes::resolve(own("shape"), own("padding"), own("text")).map_err(|error| format!("{element}: {error}"))?;
        }
        let mut fields: Fields =
            chain.iter().filter(|(name, _)| has(kind, name, gantt) && (!look_only || is_look(kind, name))).map(|(name, field)| (name.clone(), field.clone())).collect();
        for (name, value) in object.iter().filter(|(name, _)| has(kind, name, gantt)) {
            lay(&mut fields, name, value, &Origin::Element, false, true);
        }
        // Everything but the look is written into the element; a node's line is both.
        for attribute in ATTRIBUTES.iter().filter(|attribute| has(kind, attribute.name, gantt)) {
            let name = attribute.name;
            if is_look(kind, name) && !(kind == Node && name == "line") || (kind == Relation && name == "line") {
                continue;
            }
            match fields.get(name) {
                Some(field) => {
                    object.insert(name.to_string(), field.value.clone());
                }
                None => {
                    object.shift_remove(name);
                }
            }
        }
        let written = match types.last() {
            Some(last) => {
                let drawn = self.look(kind, object, &chain, last)?;
                Some(drawn)
            }
            None => None,
        };
        for attribute in ATTRIBUTES.iter().filter(|attribute| is_look(kind, attribute.name) && attribute.name != "line") {
            // A container of no type keeps the shape written on it: no type carries it.
            if kind == Container && written.is_none() && types.is_empty() && SHAPE_FIELDS.contains(&attribute.name) {
                continue;
            }
            object.shift_remove(attribute.name);
        }
        if kind == Relation && is_reset(object.get("line").unwrap_or(&Value::from(""))) {
            object.shift_remove("line");
        }
        if let (true, Node, Some(drawn)) = (gantt, kind, &written)
            && !crate::spec::STATUSES.contains(&drawn.as_str())
            && let Some(status) = types.iter().rev().find_map(|id| self.status(id))
        {
            object.insert(STATUS_FIELD.into(), Value::from(status));
        }
        let keep = match &written {
            Some(drawn) => explicit || object.contains_key(TYPE_FIELD) || types.last() != Some(drawn),
            None => false,
        };
        if keep {
            object.insert(TYPE_FIELD.into(), Value::from(written.clone().unwrap_or_default()));
        } else if !explicit {
            object.shift_remove(TYPE_FIELD);
        }
        // The types it is made of, for its classes; a relation that takes the look of its source is of no type.
        let lineage = self.book.lineage(&types);
        if !look_only && matches!(kind, Node | Child | Container | Relation | Band) && !lineage.is_empty() {
            object.insert(TYPES_FIELD.into(), Value::from(lineage));
        }
        // The name of the element as the checks name it, by the id and the ends it took.
        let text = |name: &str| object.get(name).and_then(Value::as_str).unwrap_or_default().to_string();
        let element = match kind {
            Child => element,
            Relation => format!("relation {} → {}", text("from"), text("to")),
            _ => format!("{} {}", element.split(' ').next().unwrap_or_default(), text("id")),
        };
        self.cascade.elements.push(Resolved {
            element,
            kind,
            types,
            fields,
        });
        Ok(keep.then_some(written).flatten())
    }

    /// The nearest status of a Gantt chart a type is made of: itself, else the nearest of its types, the last first.
    fn status(&self, id: &str) -> Option<String> {
        if crate::spec::STATUSES.contains(&id) {
            return Some(id.to_string());
        }
        let bases = self.book.types.get(id)?.get(TYPE_FIELD).map(|field| names(Some(&field.value))).unwrap_or_default();
        bases.iter().rev().find_map(|base| self.status(base))
    }

    fn mark_used(&mut self, id: &str) -> Result<(), String> {
        if !self.cascade.used.insert(id.to_string()) {
            return Ok(());
        }
        let bases = self.book.types[id].get(TYPE_FIELD).map(|field| names(Some(&field.value))).unwrap_or_default();
        for base in bases.iter().filter(|base| self.book.contains(base)) {
            self.mark_used(base)?;
        }
        Ok(())
    }

    /// The type the element is drawn as: its last type when its look is that type's, else a type made for its look.
    fn look(&mut self, kind: Kind, object: &Map<String, Value>, chain: &Fields, last: &str) -> Result<String, String> {
        let named = self.book.resolve(last)?;
        let looks = |fields: &Fields| -> Fields {
            fields.iter().filter(|(name, _)| attribute_of(name).is_some_and(|attribute| !attribute.look.is_empty())).map(|(name, field)| (name.clone(), field.clone())).collect()
        };
        let mut look = looks(chain);
        // The author's CSS of a node's type stays on the node: a relation takes it only by naming the type itself.
        if self.look_only {
            look.remove(CSS_FIELD);
        }
        let joins_legend = RELATION_LOOK.iter().any(|name| look.contains_key(*name)) || object.contains_key("legend");
        for (name, value) in object.iter().filter(|(name, _)| is_look(kind, name)) {
            // A work of a Gantt chart is drawn in the look of its status; its line is its own.
            if name == "line" && self.gantt && kind == Node {
                continue;
            }
            if name == "line" {
                let solid = value.as_str() == Some("solid") && !look.contains_key("line");
                if solid || (kind == Relation && !joins_legend) {
                    continue;
                }
            }
            // A box is the shape of a node without one: over a type with no shape it changes nothing.
            if name == "shape" && value.as_str() == Some("box") && !look.contains_key("shape") {
                continue;
            }
            lay(&mut look, name, value, &Origin::Element, false, true);
        }
        let values = |fields: &Fields| -> BTreeMap<String, Value> { fields.iter().map(|(name, field)| (name.clone(), field.value.clone())).collect() };
        if values(&look) == values(&looks(&named)) {
            return Ok(last.to_string());
        }
        if let Some(made) = self.cascade.made.iter().find(|made| made.base == last && values(&made.look) == values(&look)) {
            return Ok(made.id.clone());
        }
        let number = self.cascade.made.iter().filter(|made| made.base == last).count() + 1;
        let id = format!("{last}{ANONYMOUS_SEPARATOR}{number}");
        self.cascade.made.push(Made { id: id.clone(), base: last.to_string(), look });
        Ok(id)
    }
}

/// The spec's types over the book of `settings`, resolved over the spec of `spec_file`: the node types the picture
/// draws — the types of every layer and those the cascade made — go to the settings. Returns the warnings: a type of
/// the spec no element uses, a band in a sequence. A file that is no spec is left to the reading of the spec, which
/// says why.
pub fn with_spec(settings: &mut crate::settings::Settings, spec_file: &Path) -> Result<Vec<String>, String> {
    let Ok(bytes) = std::fs::read(spec_file) else { return Ok(Vec::new()) };
    let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) else { return Ok(Vec::new()) };
    if !value.is_object() {
        return Ok(Vec::new());
    }
    let folder = spec_file.parent().unwrap_or(Path::new("."));
    let (book, cascade) = resolve_spec(&mut value, &settings.book, Some(folder))?;
    settings.render.node_types = book.node_types(&cascade.made)?;
    let Ok(spec) = serde_json::from_value::<crate::spec::DiagramSpec>(value) else { return Ok(Vec::new()) };
    crate::looks::check_relations(&spec, &settings.render.node_types)?;
    Ok(warnings(&spec, &cascade, &settings.render.node_types))
}

/// A type of the spec no element uses; a band in a sequence.
fn warnings(spec: &crate::spec::DiagramSpec, cascade: &Cascade, types: &NodeTypes) -> Vec<String> {
    let mut warnings = cascade.left_out.clone();
    for id in spec.types.keys() {
        if !cascade.used.contains(id) {
            warnings.push(format!("type \"{id}\" is used by no element"));
        } else if spec.is_sequence() && types.get(id).and_then(|style| style.look.band).is_some() {
            warnings.push(format!("type \"{id}\": a band is drawn as a line in a sequence"));
        }
    }
    warnings
}

/// The book of the engine's types alone: for tests.
#[cfg(test)]
pub fn engine_book() -> Book {
    crate::project::tests::home().book(None, None).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn resolved(spec: Value) -> Result<(Value, Cascade), String> {
        let mut spec = spec;
        let (_, cascade) = resolve_spec(&mut spec, &engine_book(), None)?;
        Ok((spec, cascade))
    }

    fn node<'a>(spec: &'a Value, id: &str) -> &'a Value {
        spec["nodes"].as_array().unwrap().iter().find(|node| node["id"] == id).unwrap()
    }

    #[test]
    fn a_spec_type_no_element_uses_and_a_band_in_a_sequence_warn() {
        let spec = json!({
            "kind": "sequence",
            "types": {"flow": {"legend": "Flow", "band": 14}, "spare": {"legend": "Spare"}, "base": {"technology": "T"}, "call": {"type": "base"}},
            "nodes": [{"id": "a", "name": "A", "type": "call"}, {"id": "b", "name": "B"}],
            "relations": [{"from": "a", "to": "b", "type": "flow"}]
        });
        let mut value = spec;
        let (book, cascade) = resolve_spec(&mut value, &engine_book(), None).unwrap();
        let types = book.node_types(&cascade.made).unwrap();
        let spec: crate::spec::DiagramSpec = serde_json::from_value(value).unwrap();
        assert_eq!(warnings(&spec, &cascade, &types), ["type \"flow\": a band is drawn as a line in a sequence", "type \"spare\" is used by no element"]);
    }

    /// An element carries every type it is made of, the nearest first, each once: its classes in the picture. A
    /// relation that takes the look of its source carries none.
    #[test]
    fn an_element_carries_the_types_it_is_made_of() {
        let mut value = json!({
            "types": {"pg": {"type": "database"}, "replica": {"type": "pg"}, "proposed": {"line": "dashed"}},
            "nodes": [{"id": "a", "name": "A", "type": ["replica", "proposed"]}, {"id": "b", "name": "B"}],
            "relations": [{"from": "a", "to": "b"}]
        });
        resolve_spec(&mut value, &engine_book(), None).unwrap();
        assert_eq!(value["nodes"][0][TYPES_FIELD], json!(["proposed", "replica", "pg", "database"]));
        assert_eq!(value["nodes"][1][TYPES_FIELD], json!([NODE_DEFAULT]));
        assert!(value["relations"][0].get(TYPES_FIELD).is_none());
    }

    #[test]
    fn a_chain_takes_each_value_from_the_nearest_type() {
        let spec = json!({
            "types": {
                "a": {"type": "database", "technology": "A", "description": "from a"},
                "b": {"type": "a", "technology": "B"},
                "c": {"type": "b", "brand": "Kestrel"}
            },
            "nodes": [{"id": "n", "name": "N", "type": "c"}]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        let node = node(&spec, "n");
        assert_eq!((node["technology"].as_str(), node["description"].as_str(), node["brand"].as_str()), (Some("B"), Some("from a"), Some("Kestrel")));
        assert_eq!(node["type"], "c", "a chain that adds no look keeps its name");
        assert!(cascade.made.is_empty());
        assert!(["a", "b", "c", "database"].iter().all(|id| cascade.used.contains(*id)));
    }

    #[test]
    fn the_last_type_of_a_list_wins_and_a_type_twice_applies_at_its_last_place() {
        let spec = json!({
            "types": {"a": {"technology": "A"}, "b": {"technology": "B"}},
            "nodes": [{"id": "n", "name": "N", "type": ["a", "b"]}, {"id": "m", "name": "M", "type": ["a", "b", "a"]}]
        });
        let (spec, _) = resolved(spec).unwrap();
        assert_eq!(node(&spec, "n")["technology"], "B");
        assert_eq!(node(&spec, "m")["technology"], "A");
    }

    #[test]
    fn a_circle_and_an_unknown_type_are_errors_that_name_the_chain() {
        let circle = json!({"types": {"a": {"type": "b"}, "b": {"type": "a"}}, "nodes": [{"id": "n", "name": "N", "type": "a"}]});
        assert_eq!(resolved(circle).unwrap_err(), "type \"a\": circular chain a → b → a");
        let unknown = json!({"types": {"a": {"type": "boat"}}, "nodes": [{"id": "n", "name": "N", "type": "a"}]});
        assert_eq!(resolved(unknown).unwrap_err(), "type \"a\": unknown type \"boat\"");
        let reserved = json!({"types": {"a__1": {"legend": "A"}}, "nodes": []});
        assert_eq!(resolved(reserved).unwrap_err(), "type \"a__1\": \"__\" is reserved");
        let field = json!({"types": {"a": {"colour": "#fff"}}, "nodes": []});
        assert!(resolved(field).unwrap_err().starts_with("type \"a\": unknown field \"colour\"; fields: legend, order, icon, light, dark, color"));
    }

    #[test]
    fn objects_merge_by_key_css_joins_and_a_reset_removes() {
        let book = engine_book().with_spec(&json!({"types": {
            "a": {"type": "database", "light": {"stroke": "#123456"}, "css": "opacity: 0.8", "brand": "Kestrel"},
            "b": {"type": "a", "css": "filter: none;", "brand": "unset"},
            "c": {"type": "a", "brand": null}
        }}), None).unwrap();
        let a = book.resolve("a").unwrap();
        let database = book.resolve("database").unwrap();
        assert_eq!(a["light"].value["fill"], database["light"].value["fill"]);
        assert_eq!(a["light"].value["stroke"], "#123456");
        let b = book.resolve("b").unwrap();
        assert_eq!(b["css"].value, "opacity: 0.8; filter: none;");
        assert!(!b.contains_key("brand") && !book.resolve("c").unwrap().contains_key("brand"));
    }

    #[test]
    fn a_kind_takes_only_its_attributes() {
        let spec = json!({
            "types": {"store": {"type": "database", "brand": "Kestrel", "technology": "Ledger"}},
            "nodes": [{"id": "a", "name": "A", "type": "store"}, {"id": "b", "name": "B"}],
            "relations": [{"from": "a", "to": "b"}, {"from": "b", "to": "a", "type": "store"}]
        });
        let (spec, _) = resolved(spec).unwrap();
        let relations = spec["relations"].as_array().unwrap();
        assert!(relations.iter().all(|relation| relation.get("brand").is_none()));
        assert_eq!(relations[1]["technology"], "Ledger", "a relation has a technology");
        assert!(relations[0].get("type").is_none(), "a relation without a type keeps none while its source draws as it names");
        assert!(relations[0].get("technology").is_none(), "from its source a relation takes the look of its line alone");
    }

    #[test]
    fn a_gantt_node_without_a_type_is_planned_and_takes_days_only_there() {
        let gantt = json!({"kind": "gantt", "nodes": [{"id": "a", "name": "A", "start": "2026-01-01"}]});
        assert_eq!(node(&resolved(gantt).unwrap().0, "a")["type"], "planned");
        let heads = json!({"types": {"call": {"end": "open"}}, "nodes": [{"id": "a", "name": "A", "type": "call"}]});
        assert!(node(&resolved(heads).unwrap().0, "a").get("end").is_none(), "heads of a type are no days of a node");
    }

    #[test]
    fn a_project_change_of_a_base_reaches_a_spec_type_made_of_it() {
        let mut book = engine_book();
        let project: Map<String, Value> = serde_json::from_value(json!({"database": {"technology": "Store"}})).unwrap();
        book.push("genetic.toml", &project, None).unwrap();
        let spec = json!({"types": {"ledger": {"type": "database"}}, "nodes": [{"id": "n", "name": "N", "type": "ledger"}]});
        let mut value = spec;
        resolve_spec(&mut value, &book, None).unwrap();
        assert_eq!(node(&value, "n")["technology"], "Store");
    }

    #[test]
    fn an_own_look_makes_a_type_of_its_own_shared_by_equal_looks() {
        let spec = json!({
            "nodes": [
                {"id": "a", "name": "A", "type": "database", "light": {"fill": "#fef3c7"}},
                {"id": "b", "name": "B", "type": "database", "light": {"fill": "#fef3c7"}},
                {"id": "c", "name": "C", "type": "database"},
                {"id": "d", "name": "D", "type": "database", "line": "solid"}
            ],
            "relations": [{"from": "a", "to": "c"}]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        assert_eq!([&node(&spec, "a")["type"], &node(&spec, "b")["type"], &node(&spec, "c")["type"], &node(&spec, "d")["type"]], ["database__1", "database__1", "database", "database"]);
        assert!(node(&spec, "a").get("light").is_none(), "the look lives in the type");
        assert_eq!(cascade.made.len(), 1);
        assert_eq!(spec["relations"][0]["type"], "database", "a relation names the type its source names");
        let types = engine_book().node_types(&cascade.made).unwrap();
        assert_eq!(types["database__1"].light.fill, "#fef3c7");
        assert_eq!(types["database__1"].light.stroke, types["database"].light.stroke);
        assert_eq!(types["database__1"].legend, types["database"].legend);
    }

    #[test]
    fn a_relation_of_the_neutral_line_keeps_its_own_line_and_its_type() {
        let spec = json!({
            "nodes": [{"id": "a", "name": "A"}, {"id": "b", "name": "B"}],
            "relations": [{"from": "a", "to": "b", "line": "dashed"}, {"from": "b", "to": "a", "type": "er-1-0n", "line": "dashed"}]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        assert_eq!(spec["relations"][0]["line"], "dashed");
        assert!(spec["relations"][0].get("type").is_none());
        assert_eq!(spec["relations"][1]["type"], "er-1-0n__1", "a line over a type with a relation look is a look of its own");
        assert_eq!(cascade.made.len(), 1);
    }

    #[test]
    fn an_icon_is_the_mark_of_a_type_and_a_logo_named_by_icon_is_kept_with_advice() {
        let spec = json!({
            "nodes": [
                {"id": "a", "name": "A", "type": "backend", "icon": "assets/icons/cloud.svg"},
                {"id": "b", "name": "B", "icon": "postgresql", "children": [{"name": "C", "icon": "go"}]}
            ]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        assert_eq!(node(&spec, "a")["type"], "backend__1", "an own mark is a look of its own");
        assert!(node(&spec, "a").get("icon").is_none());
        let types = engine_book().node_types(&cascade.made).unwrap();
        assert_eq!(types["backend__1"].icon_svg, types["cloud"].icon_svg);
        let b = node(&spec, "b");
        assert_eq!((b["type"].as_str(), b["_logo"].as_str(), b["children"][0]["_logo"].as_str()), (Some("backend"), Some("postgresql"), Some("go")));
        assert_eq!(cascade.advice, [
            "node b: \"icon\" names a logo — write \"brand\": \"postgresql\"",
            "node b, child \"C\": \"icon\" names a logo — write \"brand\": \"go\"",
        ]);
    }

    /// A shape shows the icon of its type only when an author named it: the engine's own types name theirs for the
    /// legend; a type of the spec, or the element, names one on purpose.
    #[test]
    fn an_icon_is_named_by_an_author_not_by_the_engine() {
        let spec = json!({
            "types": {"ledger": {"type": "database", "shape": "cylinder"}, "signed": {"type": "actor", "icon": "assets/icons/cloud.svg"}},
            "nodes": [{"id": "a", "name": "A", "type": "actor", "icon": "assets/icons/cloud.svg"}]
        });
        let (_, cascade) = resolved(spec.clone()).unwrap();
        let book = engine_book().with_spec(&spec, None).unwrap();
        let types = book.node_types(&cascade.made).unwrap();
        assert!(!types["actor"].icon_named && !types["database"].icon_named && !types["ledger"].icon_named);
        assert!(types["signed"].icon_named && types["actor__1"].icon_named);
        assert!(!types["actor"].shows_type_mark(true) && types["actor"].shows_type_mark(false) && types["signed"].shows_type_mark(true));
    }

    #[test]
    fn an_error_of_an_element_names_the_types_it_took_values_from() {
        let spec = json!({
            "types": {"store": {"type": "database", "id": "ledger"}, "copy": {"type": "store"}},
            "nodes": [{"id": "ledger", "name": "A"}, {"name": "B", "type": "copy"}]
        });
        let text = serde_json::to_vec(&spec).unwrap();
        let error = crate::spec::spec_of(&text).unwrap_err();
        assert_eq!(error, "node ledger is duplicated (values from types copy → store → database)");
    }

    #[test]
    fn css_is_declarations_that_stay_inside_the_element() {
        let good = ["opacity: 0.8; filter: drop-shadow(0 0 4px #f59e0b)", "content: \"a; b\"", "background: url(\"data:image/png;base64,AA\")", "--glow: 4px;"];
        for css in good {
            assert_eq!(check_css("type \"x\"", css), Ok(()), "{css}");
        }
        let bad = [
            ("g { fill: red }", "\"{\""),
            ("@import url(x.css)", "@import"),
            ("fill: red; } svg { fill: blue", "\"}\""),
            ("background: url(https://example.org/a.png)", "an address other than data:"),
            ("background: url('https://example.org/a.png')", "an address other than data:"),
            ("width: expression(alert(1))", "expression("),
            ("background: javascript:alert(1)", "javascript:"),
            ("fill: red</style>", "\"<\""),
            ("fill \\: red", "\"\\\""),
            ("fill red", "\"fill red\" without \":\""),
            ("Fill: red", "the property \"Fill\""),
        ];
        for (css, what) in bad {
            assert_eq!(check_css("type \"x\"", css), Err(format!("type \"x\": css: {what} is not allowed; write declarations \"property: value\"")), "{css}");
        }
        let spec = json!({"nodes": [{"id": "a", "name": "A", "css": "g { }"}]});
        assert_eq!(resolved(spec).unwrap_err(), "node a: css: \"{\" is not allowed; write declarations \"property: value\"");
    }

    #[test]
    fn a_relation_takes_no_css_from_its_source() {
        let spec = json!({
            "types": {"urgent": {"type": "backend", "css": "opacity: 0.8"}},
            "nodes": [{"id": "a", "name": "A", "type": "urgent"}, {"id": "b", "name": "B", "type": "urgent"}],
            "relations": [{"from": "a", "to": "b"}, {"from": "b", "to": "a", "type": "urgent"}]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        assert_eq!(spec["relations"][0]["type"], "urgent__1");
        assert_eq!(spec["relations"][1]["type"], "urgent", "a relation that names the type takes its CSS");
        assert!(!cascade.made[0].look.contains_key("css"));
    }

    #[test]
    fn tags_fans_flows_containers_and_bands_take_their_attributes_from_types() {
        let spec = json!({
            "types": {
                "night": {"label": "night", "description": "after dark", "color": "#123456"},
                "pair": {"label": "both ways", "technology": "TCP"},
                "lane": {"kind": "top-to-bottom", "line": "dotted", "light": {"fill": "#fef3c7"}, "brand": "Kafka"}
            },
            "tags": [{"id": "late", "type": "night"}],
            "fans": [{"id": "f", "type": "pair"}],
            "flows": [{"id": "w", "type": "lane", "items": ["a", "b"]}],
            "containers": [{"id": "c", "type": "lane", "contains": ["a"]}],
            "grid": {"rows": [{"id": "top", "type": "lane"}]},
            "nodes": [{"id": "a", "name": "A", "tags": ["late"], "row": "top"}, {"id": "b", "name": "B", "row": "top"}],
            "relations": [{"from": "a", "to": "b", "fan": "f", "type": "lane"}]
        });
        let (spec, _) = resolved(spec).unwrap();
        assert_eq!(spec["tags"][0], json!({"id": "late", "label": "night", "description": "after dark", "color": "#123456"}));
        assert_eq!(spec["fans"][0], json!({"id": "f", "label": "both ways", "technology": "TCP"}));
        assert_eq!(spec["flows"][0]["kind"], "top-to-bottom");
        assert!(spec["flows"][0].get("type").is_none() && spec["flows"][0].get("line").is_none());
        let container = &spec["containers"][0];
        assert_eq!((container["line"].as_str(), container["type"].as_str()), (Some("dotted"), Some("lane")));
        assert!(container.get("brand").is_none());
        assert_eq!(spec["grid"]["rows"][0]["line"], "dotted");
        assert!(spec["relations"][0].get("brand").is_none(), "a brand of a type does not reach a relation");
    }

    #[test]
    fn a_list_draws_as_one_type_with_the_look_of_the_fold() {
        let spec = json!({
            "types": {"proposed": {"line": "dashed", "legend": false}},
            "nodes": [{"id": "a", "name": "A", "type": ["backend", "proposed"]}]
        });
        let (spec, cascade) = resolved(spec).unwrap();
        let node = node(&spec, "a");
        assert_eq!(node["type"], "proposed__1");
        assert_eq!(node["line"], "dashed", "the line of a type is the border of its nodes");
        let types = engine_book().with_spec(&json!({"types": {"proposed": {"line": "dashed", "legend": false}}}), None).unwrap().node_types(&cascade.made).unwrap();
        let backend = &types["backend"];
        let made = &types["proposed__1"];
        assert_eq!((&made.light, &made.icon, made.legend.as_str()), (&backend.light, &backend.icon, ""));
    }
}
