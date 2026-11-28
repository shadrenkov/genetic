//! The folders the engine reads on every run: its own folder and the project's.
//!
//! The engine folder holds the node types `node.types.toml` with their icon files, and the brands `assets/brands/`.
//! The `--home` flag sets the folder; without it the engine looks for `node.types.toml` next to the binary and up the
//! directory tree.
//!
//! The project folder holds what a project keeps beside its diagrams. `genetic.toml` — whether the font is cut to a
//! picture, the legend title, the default `style` of every diagram, fields of node types, the tags of every diagram and
//! what every picture carries; `brands/` — brand icons with an optional `brands.json` of keywords; `pictures/` — node
//! pictures. Each item is looked for beside the picture the command writes, then beside the spec; the first place that
//! has it gives it. The files hold the project's choices: the engine has no rule of any project.
//!
//! A brand icon is a `<name>.svg` or `<name>.png` file of the first brand folder that has one, embedded into the SVG
//! as a data URI: the picture needs no network and no neighbouring files. A node picture is a `<name>.svg` file of the
//! picture folder; its markup is embedded as it is, so it uses the style variables of the diagram and follows the theme.
//! The picture of a tag is a file of the same folder.

use crate::settings::NodeTypeStyle;
use crate::spec::{LoadedSpec, SpecTag};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const NODE_TYPES_FILE: &str = "node.types.toml";

const PROJECT_FILE: &str = "genetic.toml";
const BRAND_FOLDER: &str = "brands";
const PICTURE_FOLDER: &str = "pictures";
/// The keywords of the brands of a brand folder.
const BRAND_BOOK: &str = "brands.json";

const ICON_EXTENSIONS: [(&str, &str); 3] = [
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
];

/// The alphabet of base64: the value of a character is its place.
const BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// The padding of the last group of base64.
const BASE64_PAD: u8 = b'=';

pub type NodeTypes = BTreeMap<String, NodeTypeStyle>;
/// Types as a spec or a project file gives them: id → fields, in the order of the file.
pub type GivenTypes = serde_json::Map<String, serde_json::Value>;

pub struct Home {
    root: PathBuf,
}

/// `genetic.toml`: every section is optional; an unknown section or key is an error.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    /// `render.font_optimization` of the model for every picture of the project.
    font_optimization: Option<bool>,
    #[serde(default)]
    legend: LegendSection,
    #[serde(default)]
    style: serde_json::Map<String, serde_json::Value>,
    /// Read as a spec's `types`, in the order of the file: the order of new types in the legend.
    #[serde(default)]
    types: GivenTypes,
    /// The tags of every diagram by their ids, in the order of the file: read by `ProjectTag`.
    #[serde(default)]
    tags: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    picture: PictureSection,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct LegendSection {
    title: Option<String>,
}

/// `[picture]`: what every picture of the project carries besides the drawing.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PictureSection {
    /// Every picture also carries a draw.io diagram, as with `--drawio`.
    #[serde(default)]
    drawio: bool,
    /// Every picture carries the credit in its bottom-right corner, as by default; false — none does.
    credit: Option<bool>,
}

/// A tag of `genetic.toml`: the fields of a tag of a spec, its id the key of its section.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectTag {
    label: Option<String>,
    description: Option<String>,
    color: Option<String>,
    picture: Option<String>,
    hint: Option<String>,
}

impl ProjectFile {
    /// The tags of the file in its order, each checked as a tag of a spec.
    fn tags(&self) -> Result<Vec<SpecTag>, String> {
        let tag = |(id, fields): (&String, &serde_json::Value)| {
            let read: ProjectTag = serde_json::from_value(fields.clone()).map_err(|error| format!("tag {id}: {error}"))?;
            let tag = SpecTag {
                id: id.clone(),
                label: read.label,
                description: read.description,
                color: read.color,
                picture: read.picture,
                hint: read.hint,
                of_project: true,
            };
            crate::spec::validate_tag(&tag)?;
            Ok(tag)
        };
        self.tags.iter().map(tag).collect()
    }
}

/// `brands.json`: brands with their icon names and the words of a product name that point to them. Other fields are
/// notes for people.
#[derive(Deserialize)]
struct BrandBook {
    brands: Vec<BookEntry>,
}

#[derive(Deserialize)]
struct BookEntry {
    icon: String,
    #[serde(default)]
    keywords: Vec<String>,
}

/// A folder of brand icons with the keywords of its `brands.json`, in lower case, longest first.
#[derive(Debug, Clone)]
struct BrandFolder {
    folder: PathBuf,
    keywords: Vec<(String, String)>,
}

/// What the project folders give a drawing. Without them: the engine's brands, the pictures beside the spec, nothing
/// else.
#[derive(Debug, Clone, Default)]
pub struct Project {
    /// `genetic.toml`, when there is one.
    file: Option<PathBuf>,
    font_optimization: Option<bool>,
    legend_title: Option<String>,
    /// The default style of every diagram: the keys and values of a spec's `style`.
    style: serde_json::Map<String, serde_json::Value>,
    /// The node types: fields of known types and new types, by the rule of a spec's `types`.
    types: GivenTypes,
    /// The tags every diagram may carry, in the order of the file: under the spec's own tags.
    tags: Vec<SpecTag>,
    /// Brand icons: the project's folder before the engine's.
    brands: Vec<BrandFolder>,
    pictures: PathBuf,
    /// Every picture carries a draw.io diagram: `[picture] drawio` of `genetic.toml`.
    drawio: bool,
    /// No picture carries the credit: `[picture] credit = false` of `genetic.toml`.
    no_credit: bool,
}

pub struct IconFolder {
    folders: Vec<PathBuf>,
    pictures: Option<PathBuf>,
}

/// A node picture: the view box of its file and the markup inside the root element.
pub struct Picture {
    pub view_box: [f64; 4],
    pub content: String,
}

impl Home {
    /// Folder from the flag, or the one found from the binary upwards.
    pub fn locate(explicit: Option<&Path>) -> Result<Home, String> {
        if let Some(root) = explicit {
            return Home::at(root);
        }
        let executable =
            std::env::current_exe().map_err(|error| format!("binary path: {error}"))?;
        executable
            .ancestors()
            .skip(1)
            .find(|folder| folder.join(NODE_TYPES_FILE).is_file())
            .map(|folder| Home {
                root: folder.to_path_buf(),
            })
            .ok_or_else(|| {
                format!(
                    "engine folder with {NODE_TYPES_FILE} not found above {}; set it with --home",
                    executable.display()
                )
            })
    }

    pub fn at(root: &Path) -> Result<Home, String> {
        if !root.join(NODE_TYPES_FILE).is_file() {
            return Err(format!("{}: no {NODE_TYPES_FILE} file", root.display()));
        }
        Ok(Home {
            root: root.to_path_buf(),
        })
    }

    /// Product brands: `<name>.svg` or `<name>.png` icons with the keywords of `brands.json`.
    fn brand_folder(&self) -> PathBuf {
        self.root.join("assets/brands")
    }

    /// Node types of the engine folder, overlaid by the caller's file if given.
    pub fn node_types(&self, overrides_file: Option<&Path>) -> Result<NodeTypes, String> {
        self.book(None, overrides_file)?.node_types(&[])
    }

    /// The book of types before a spec's: the engine folder's, every type checked to name its legend place and
    /// label, its icon and its colours; the project's, given with the file they come from, by the rule of a spec's
    /// `types`; the caller's file. Each layer changes only the fields it names; an icon path starts at the folder of
    /// the file that sets it.
    pub fn book(&self, project: Option<(&GivenTypes, &Path)>, overrides_file: Option<&Path>) -> Result<crate::cascade::Book, String> {
        let engine = read_types(&self.root.join(NODE_TYPES_FILE))?;
        with_icons(engine.clone())?;
        let mut book = crate::cascade::Book::default();
        book.push(NODE_TYPES_FILE, &json_types(engine)?, None).map_err(|error| format!("{NODE_TYPES_FILE}: {error}"))?;
        if let Some((given, file)) = project {
            let folder = file.parent().unwrap_or(Path::new("."));
            let source = file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned());
            book.push(&source, given, Some(folder)).map_err(|error| format!("{}: {error}", file.display()))?;
            for id in given.keys() {
                book.resolve(id).map_err(|error| format!("{}: {error}", file.display()))?;
            }
        }
        if let Some(file) = overrides_file {
            let source = file.file_name().map_or_else(|| file.display().to_string(), |name| name.to_string_lossy().into_owned());
            book.push(&source, &json_types(read_types(file)?)?, None).map_err(|error| format!("{}: {error}", file.display()))?;
        }
        Ok(book)
    }
}

/// A table of types as the JSON a spec gives types in.
fn json_types(table: toml::Table) -> Result<GivenTypes, String> {
    match serde_json::to_value(table).map_err(|error| format!("{NODE_TYPES_FILE}: {error}"))? {
        serde_json::Value::Object(types) => Ok(types),
        _ => unreachable!("a table is an object"),
    }
}

/// Node types of a merged table, each with the markup of the icon file its `icon` field names.
fn with_icons(table: toml::Table) -> Result<NodeTypes, String> {
    let mut types: NodeTypes = toml::Value::Table(table)
        .try_into()
        .map_err(|error| format!("{NODE_TYPES_FILE}: {error}"))?;
    for (name, style) in &mut types {
        if style.icon.is_empty() {
            style.icon_svg = String::new();
            continue;
        }
        let file = Path::new(&style.icon);
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("icon of type {name}: {}: {error}", file.display()))?;
        style.icon_svg = svg_content(&text)
            .ok_or_else(|| format!("{}: no <svg>…</svg> markup", file.display()))?
            .to_string();
    }
    Ok(types)
}

/// Node types file with every relative `icon` path resolved against the file's folder.
fn read_types(file: &Path) -> Result<toml::Table, String> {
    let table: toml::Table = std::fs::read_to_string(file)
        .map_err(|error| format!("{}: {error}", file.display()))?
        .parse()
        .map_err(|error| format!("{}: {error}", file.display()))?;
    resolved_types(table, file)
}

/// Node types of a file, checked, with every relative `icon` path resolved against the file's folder.
fn resolved_types(mut table: toml::Table, file: &Path) -> Result<toml::Table, String> {
    let folder = file.parent().unwrap_or(Path::new("."));
    for (id, section) in table.iter_mut() {
        if let toml::Value::Table(fields) = section {
            let fields = serde_json::to_value(fields).map_err(|error| format!("{}: {error}", file.display()))?;
            crate::cascade::check_fields(id, fields.as_object().expect("a table is an object"), NODE_TYPES_FILE).map_err(|error| format!("{}: {error}", file.display()))?;
        }
        if let Some(toml::Value::String(icon)) = section.get_mut("icon") {
            let resolved = folder.join(icon.as_str()).to_string_lossy().into_owned();
            *icon = resolved;
        }
    }
    Ok(table)
}

/// Markup inside the root `<svg …>`: the renderer puts it into the icon square.
pub(crate) fn svg_content(text: &str) -> Option<&str> {
    let start = text.find("<svg")?;
    let open_end = start + text[start..].find('>')? + 1;
    let close = text.rfind("</svg>")?;
    (close >= open_end).then(|| text[open_end..close].trim())
}

impl Project {
    /// The items beside the picture, then beside the spec; the first place that has an item gives it. The pictures
    /// of a place that has none are looked for beside the spec, so an error names that folder.
    pub fn find(home: &Home, picture_folder: &Path, spec_folder: &Path) -> Result<Project, String> {
        let places = [picture_folder, spec_folder];
        let first = |item: &str, is: fn(&Path) -> bool| places.iter().map(|place| place.join(item)).find(|path| is(path));
        let mut project = Project {
            pictures: first(PICTURE_FOLDER, Path::is_dir).unwrap_or_else(|| spec_folder.join(PICTURE_FOLDER)),
            ..Project::default()
        };
        if let Some(folder) = first(BRAND_FOLDER, Path::is_dir) {
            project.brands.push(brand_folder(folder)?);
        }
        project.brands.push(brand_folder(home.brand_folder())?);
        if let Some(file) = first(PROJECT_FILE, Path::is_file) {
            let named = |error: String| format!("{}: {error}", file.display());
            let text = std::fs::read_to_string(&file).map_err(|error| named(error.to_string()))?;
            let read: ProjectFile = toml::from_str(&text).map_err(|error| named(error.message().to_string()))?;
            // A key the style of a spec does not take is an error here too.
            serde_json::from_value::<crate::spec::Style>(serde_json::Value::Object(read.style.clone()))
                .map_err(|error| named(format!("style: {error}")))?;
            project.tags = read.tags().map_err(named)?;
            (project.legend_title, project.style, project.types) = (read.legend.title, read.style, read.types);
            (project.drawio, project.no_credit) = (read.picture.drawio, read.picture.credit == Some(false));
            project.font_optimization = read.font_optimization;
            project.file = Some(file);
        }
        Ok(project)
    }

    /// The settings `genetic.toml` gives, as a table of the model: its legend title, whether the font is cut and
    /// whether the pictures carry the credit — an empty credit text carries none.
    pub fn settings(&self) -> Option<toml::Table> {
        let mut render = toml::Table::new();
        if let Some(title) = &self.legend_title {
            render.insert("legend_title".to_string(), toml::Value::String(title.clone()));
        }
        if let Some(cut) = self.font_optimization {
            render.insert("font_optimization".to_string(), toml::Value::Boolean(cut));
        }
        if self.no_credit {
            render.insert("credit_text".to_string(), toml::Value::String(String::new()));
        }
        (!render.is_empty()).then(|| toml::Table::from_iter([("render".to_string(), toml::Value::Table(render))]))
    }

    /// Every picture of the project carries a draw.io diagram: `[picture] drawio` of `genetic.toml`.
    pub fn drawio(&self) -> bool {
        self.drawio
    }

    /// The node types `genetic.toml` gives, with the file their icons are found beside.
    pub fn types(&self) -> Option<(&GivenTypes, &Path)> {
        self.file.as_deref().filter(|_| !self.types.is_empty()).map(|file| (&self.types, file))
    }

    /// The tags `genetic.toml` gives, in the order of the file.
    pub fn tags(&self) -> &[SpecTag] {
        &self.tags
    }

    /// The brand icons and the node pictures of a drawing.
    pub fn icons(&self) -> IconFolder {
        IconFolder::in_folders(self.brands.iter().map(|brands| brands.folder.clone()).collect()).with_pictures(&self.pictures)
    }

    /// The project's part of a spec: its default style under the spec's own, key by key, and an icon for every
    /// `brand`. A key of the default a kind does not take is left out for it. Returns the advice of the brands.
    pub fn apply(&self, loaded: &mut LoadedSpec) -> Result<Vec<String>, String> {
        let spec = &mut loaded.spec;
        if !self.style.is_empty() {
            let mut style = self.style.clone();
            if !spec.is_sequence() {
                style.remove("activations");
            }
            if spec.is_gantt() {
                style.remove("animation");
            }
            let own: serde_json::Value = serde_json::from_str(&loaded.text).map_err(|error| error.to_string())?;
            if let Some(serde_json::Value::Object(own)) = own.get("style") {
                style.extend(own.clone());
            }
            spec.style = serde_json::from_value(serde_json::Value::Object(style)).map_err(|error| format!("style: {error}"))?;
        }
        // A Gantt chart draws no icons; its warning names the field.
        let mut advice = Vec::new();
        if spec.is_gantt() {
            return Ok(advice);
        }
        let icons = self.icons();
        for node in &mut spec.nodes {
            let element = format!("node {}", node.id);
            self.give_icon(&icons, &element, node.brand.as_deref(), &mut node.logo, &mut advice);
            for child in &mut node.children {
                let element = format!("{element}, child \"{}\"", child.name);
                self.give_icon(&icons, &element, child.brand.as_deref(), &mut child.logo, &mut advice);
            }
        }
        Ok(advice)
    }

    /// The icon of a brand, unless the element names its icon itself.
    fn give_icon(&self, icons: &IconFolder, element: &str, brand: Option<&str>, icon: &mut Option<String>, advice: &mut Vec<String>) {
        let Some(brand) = brand else { return };
        match icon {
            Some(icon) => advice.push(format!("{element}: icon and brand are both given — the icon \"{icon}\" is drawn; drop one")),
            None => match self.brand_icon(icons, brand) {
                Some(found) => *icon = Some(found),
                None => advice.push(format!(
                    "{element}: no icon for brand \"{brand}\" — add it to {BRAND_FOLDER}/ beside the diagrams, or drop the field"
                )),
            },
        }
    }

    /// The icon of a product name, first hit wins: the longest keyword of the project's `brands.json`, then of the
    /// engine's, found in the name as a whole word, case ignored; else an icon file named as the brand in lower case,
    /// its spaces turned to hyphens. A keyword whose icon has no file is passed over.
    fn brand_icon(&self, icons: &IconFolder, brand: &str) -> Option<String> {
        let name = brand.to_lowercase();
        let hit = self.brands.iter().find_map(|folder| {
            folder.keywords.iter().find(|(keyword, icon)| whole_word(&name, keyword) && icons.has(icon)).map(|(_, icon)| icon.clone())
        });
        hit.or_else(|| Some(name.split_whitespace().collect::<Vec<_>>().join("-")).filter(|file| icons.has(file)))
    }
}

/// A folder of brand icons with its keywords; a folder without `brands.json` has none.
fn brand_folder(folder: PathBuf) -> Result<BrandFolder, String> {
    let book = folder.join(BRAND_BOOK);
    let mut keywords = Vec::new();
    if book.is_file() {
        let text = std::fs::read_to_string(&book).map_err(|error| format!("{}: {error}", book.display()))?;
        let read: BrandBook = serde_json::from_str(&text).map_err(|error| format!("{}: {error}", book.display()))?;
        for entry in read.brands {
            keywords.extend(entry.keywords.iter().map(|keyword| (keyword.to_lowercase(), entry.icon.clone())));
        }
    }
    // The longest first, so the first hit is the longest; a stable sort keeps the order of the file between equals.
    keywords.sort_by_key(|(keyword, _)| std::cmp::Reverse(keyword.chars().count()));
    Ok(BrandFolder { folder, keywords })
}

/// The word stands in the text whole: no letter or digit right before or after it.
fn whole_word(text: &str, word: &str) -> bool {
    let apart = |character: Option<char>| !character.is_some_and(char::is_alphanumeric);
    !word.is_empty()
        && text.match_indices(word).any(|(at, _)| apart(text[..at].chars().next_back()) && apart(text[at + word.len()..].chars().next()))
}

impl IconFolder {
    #[cfg(test)]
    pub fn new(folder: Option<&Path>) -> IconFolder {
        IconFolder::in_folders(folder.map(Path::to_path_buf).into_iter().collect())
    }

    /// Brand icons of several folders: the first that has an icon gives it.
    fn in_folders(folders: Vec<PathBuf>) -> IconFolder {
        IconFolder { folders, pictures: None }
    }

    /// The same folder of brand icons with a folder of node pictures.
    pub fn with_pictures(mut self, folder: &Path) -> IconFolder {
        self.pictures = Some(folder.to_path_buf());
        self
    }

    /// Picture `<name>.svg` of the picture folder. The engine changes nothing in the markup: it drops what stands
    /// before the root element, the root element itself and the comments.
    pub fn picture(&self, name: &str) -> Result<Picture, String> {
        let folder = self.pictures.as_ref().ok_or("no picture folder")?;
        let file = folder.join(format!("{name}.svg"));
        let text = std::fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        parse_picture(&text).map_err(|error| format!("{}: {error}", file.display()))
    }

    /// Every picture the spec names is there and can be drawn: checked before the search, not after it.
    pub fn check_pictures(&self, spec: &crate::spec::DiagramSpec) -> Result<(), String> {
        for node in &spec.nodes {
            if let Some(name) = &node.picture {
                self.picture(name).map_err(|error| format!("node {}: picture {name}: {error}", node.id))?;
            }
        }
        // A tag picture is a picture of the folder too, never a brand icon. A Gantt chart draws no tags.
        for tag in spec.tags.iter().filter(|_| !spec.is_gantt()) {
            if let Some(name) = &tag.picture {
                self.picture(name).map_err(|error| format!("tag {}: picture {name}: {error}", tag.id))?;
            }
        }
        if let Some(grid) = &spec.grid {
            let bands = grid.rows.iter().map(|band| ("row", band)).chain(grid.columns.iter().map(|band| ("column", band)));
            for (dimension, band) in bands.chain(grid.areas.iter().map(|band| ("area", band))) {
                if let Some(name) = &band.picture {
                    self.picture(name).map_err(|error| format!("{dimension} {}: picture {name}: {error}", band.id))?;
                }
            }
        }
        for container in &spec.containers {
            if let Some(name) = &container.picture {
                self.picture(name).map_err(|error| format!("container {}: picture {name}: {error}", container.id))?;
            }
        }
        Ok(())
    }

    /// Data URI of the icon, or None when no folder has its file.
    pub fn data_uri(&self, icon: &str) -> Option<String> {
        let (file, media_type) = self.icon_file(icon)?;
        let bytes = std::fs::read(file).ok()?;
        Some(format!("data:{media_type};base64,{}", base64_encode(&bytes)))
    }

    /// A folder has the file of the icon.
    fn has(&self, icon: &str) -> bool {
        self.icon_file(icon).is_some()
    }

    /// The file of the icon in the first folder that has one, with its media type.
    fn icon_file(&self, icon: &str) -> Option<(PathBuf, &'static str)> {
        self.folders.iter().find_map(|folder| {
            ICON_EXTENSIONS.iter().map(|(extension, media_type)| (folder.join(format!("{icon}.{extension}")), *media_type)).find(|(file, _)| file.is_file())
        })
    }
}

fn parse_picture(text: &str) -> Result<Picture, String> {
    let start = text.find("<svg").ok_or("no <svg> root")?;
    let open_end = start + text[start..].find('>').ok_or("no <svg> root")? + 1;
    let close = text.rfind("</svg>").filter(|close| *close >= open_end).ok_or("no </svg>")?;
    let root = &text[start..open_end];
    let view_box: Vec<f64> = root
        .split_once("viewBox=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| {
            value
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter_map(|part| part.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    let view_box: [f64; 4] = view_box.try_into().map_err(|_| "the root needs viewBox=\"x y width height\"")?;
    if view_box[2] <= 0.0 || view_box[3] <= 0.0 {
        return Err("the viewBox has no size".into());
    }
    let mut content = String::new();
    let mut rest = &text[open_end..close];
    while let Some(comment) = rest.find("<!--") {
        content.push_str(&rest[..comment]);
        rest = rest[comment..].find("-->").map_or("", |end| &rest[comment + end + 3..]);
    }
    content.push_str(rest);
    for forbidden in ["<svg", "<script", "<foreignObject"] {
        if content.contains(forbidden) {
            return Err(format!("{forbidden}> inside a picture is not allowed"));
        }
    }
    Ok(Picture { view_box, content: content.trim().to_string() })
}

/// The bytes in base64 with padding.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(BASE64_ALPHABET[(triple >> 18 & 63) as usize] as char);
        out.push(BASE64_ALPHABET[(triple >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[(triple >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[(triple & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// The bytes of a base64 text with padding; white space is passed over. None — a character outside the alphabet, a
/// group cut short or padding inside the text.
pub(crate) fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const BITS: u32 = 6;
    const GROUP: usize = 4;
    let characters: Vec<u8> = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
    if characters.len() % GROUP != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(characters.len() / GROUP * 3);
    let groups = characters.len() / GROUP;
    for (index, group) in characters.chunks(GROUP).enumerate() {
        let padding = group.iter().rev().take_while(|&&byte| byte == BASE64_PAD).count();
        if padding > 2 || (padding > 0 && index + 1 < groups) {
            return None;
        }
        let mut triple = 0u32;
        for &byte in &group[..GROUP - padding] {
            let value = BASE64_ALPHABET.iter().position(|&letter| letter == byte)? as u32;
            triple = triple << BITS | value;
        }
        triple <<= BITS * padding as u32;
        let bytes = triple.to_be_bytes();
        out.extend_from_slice(&bytes[1..GROUP - padding]);
    }
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn home() -> Home {
        Home::at(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn reads_node_types_with_icons() {
        let types = home().node_types(None).unwrap();
        assert_eq!(types["backend"].legend, "Service");
        assert_eq!(types["exception"].light.stroke, "#dc2626");
        assert!(types["frontend"].icon.ends_with("assets/icons/frontend.svg"));
        assert!(types["frontend"].icon_svg.starts_with("<rect"));
    }

    #[test]
    fn reads_the_data_model_types() {
        let types = home().node_types(None).unwrap();
        assert_eq!(types["table"].legend, "Table");
        assert_eq!(types["file"].legend, "File");
        assert!(types["table"].icon.ends_with("assets/icons/table.svg"));
        assert!(types["file"].icon.ends_with("assets/icons/file.svg"));
        assert!(types["table"].icon_svg.starts_with("<rect"));
        assert!(types["file"].icon_svg.starts_with("<path"));
        // Neither repeats the colours of the type it stands beside.
        assert_ne!(types["table"].light.stroke, types["database"].light.stroke);
        assert_ne!(types["file"].light.stroke, types["external"].light.stroke);
        assert_eq!(types["message"].legend, "Message");
        assert!(types["message"].icon_svg.starts_with("<rect"));
        assert_ne!(types["message"].light.stroke, types["messagebus"].light.stroke);
    }

    #[test]
    fn reads_the_sequence_block_types() {
        let types = home().node_types(None).unwrap();
        for (kind, legend, start) in [("loop", "Loop", "<path"), ("par", "Parallel", "<path"), ("critical", "Critical", "<rect")] {
            assert_eq!(types[kind].legend, legend);
            assert!(types[kind].icon.ends_with(&format!("assets/icons/{kind}.svg")));
            assert!(types[kind].icon_svg.starts_with(start), "{kind}");
        }
        // A block of one of them is told from a block without a type and from each other.
        let strokes: crate::hashing::HashSet<&str> =
            ["loop", "par", "critical", "condition", "exception", "cloud"].iter().map(|kind| types[*kind].light.stroke.as_str()).collect();
        assert_eq!(strokes.len(), 6);
    }

    #[test]
    fn overrides_replace_only_given_fields() {
        let file =
            std::env::temp_dir().join(format!("genetic-node-types-{}.toml", std::process::id()));
        std::fs::write(&file, "[backend]\nlegend = \"Server\"\n").unwrap();
        let types = home().node_types(Some(&file)).unwrap();
        std::fs::remove_file(&file).ok();
        assert_eq!(types["backend"].legend, "Server");
        assert_eq!(types["backend"].light.stroke, "#059669");
        assert_eq!(types["frontend"].legend, "Frontend");
    }

    #[test]
    fn caller_icon_resolves_against_its_file() {
        let folder = std::env::temp_dir().join(format!("genetic-icons-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("gear.svg"), r#"<svg viewBox="0 0 16 16"><circle r="4"/></svg>"#).unwrap();
        let file = folder.join("types.toml");
        std::fs::write(&file, "[backend]\nicon = \"gear.svg\"\n").unwrap();
        let types = home().node_types(Some(&file)).unwrap();
        std::fs::remove_dir_all(&folder).ok();
        assert_eq!(types["backend"].icon_svg, r#"<circle r="4"/>"#);
        assert!(types["frontend"].icon_svg.starts_with("<rect"));
    }

    #[test]
    fn extracts_svg_content() {
        assert_eq!(svg_content(r#"<svg a="1"><path/></svg>"#), Some("<path/>"));
        assert_eq!(svg_content("<path/>"), None);
    }

    fn engine() -> Project {
        let home = home();
        let nowhere = std::env::temp_dir().join(format!("genetic-no-project-{}", std::process::id()));
        Project::find(&home, &nowhere, &nowhere).unwrap()
    }

    #[test]
    fn finds_a_brand_by_a_product_name_in_the_engine_dictionary() {
        let project = engine();
        let icon = |name: &str| project.brand_icon(&project.icons(), name);
        assert_eq!(icon("PostgreSQL 16").as_deref(), Some("postgresql"));
        assert_eq!(icon("postgres").as_deref(), Some("postgresql"));
        assert_eq!(icon("Apache Kafka 3.7").as_deref(), Some("apache-kafka"));
        // The longest keyword wins, and a keyword is found only as a whole word.
        assert_eq!(icon("Apache APISIX gateway").as_deref(), Some("apache-apisix"));
        assert_eq!(icon("Go 1.22").as_deref(), Some("go"));
        assert_eq!(icon("Google Cloud"), None);
        assert_eq!(icon("RedPanda Connect").as_deref(), Some("redpanda"));
        assert_eq!(icon("RabbitMQ 3.13").as_deref(), Some("rabbitmq"));
        assert_eq!(icon("GitLab CI").as_deref(), Some("gitlab"));
        assert_eq!(icon("Foo Bar"), None);
    }

    /// The node types a `genetic.toml` of this text gives over the engine's.
    fn types_of(text: &str) -> Result<NodeTypes, String> {
        let read: ProjectFile = toml::from_str(text).map_err(|error| error.message().to_string())?;
        home().book(Some((&read.types, Path::new("genetic.toml"))), None)?.node_types(&[])
    }

    #[test]
    fn the_types_of_genetic_toml_follow_the_rule_of_a_spec() {
        let engine = home().node_types(None).unwrap();
        let types = types_of(concat!(
            "[types.ledger]\nlegend = \"Ledger\"\nlight = { fill = \"#fef3c7\", stroke = \"#b45309\" }\n",
            "dark = { stroke = \"#fbbf24\" }\n[types.archive]\nlegend = \"Archive\"\n",
            "[types.backend]\nlegend = \"Yard service\"\n",
        ))
        .unwrap();
        // A new type stands after every type of the engine, in the order of the file,
        // without an icon, and takes the colours it does not name from the default type.
        let (ledger, archive) = (&types["ledger"], &types["archive"]);
        assert_eq!((ledger.legend.as_str(), ledger.light.fill.as_str(), ledger.dark.stroke.as_str()), ("Ledger", "#fef3c7", "#fbbf24"));
        assert_eq!(ledger.dark.fill, engine[&crate::spec::default_node_type()].dark.fill);
        assert!(engine.values().all(|style| style.order < ledger.order) && ledger.order < archive.order);
        assert_eq!((ledger.icon.as_str(), ledger.icon_svg.as_str()), ("", ""));
        // A known type takes the field named and keeps the others.
        assert_eq!(types["backend"].legend, "Yard service");
        assert_eq!((&types["backend"].light, &types["backend"].icon_svg), (&engine["backend"].light, &engine["backend"].icon_svg));
        // The errors of a spec's types, named by the file.
        // A new type needs nothing: without a legend it adds no item.
        assert_eq!(types_of("[types.ledger]\nlight = { fill = \"#fef3c7\" }\n").unwrap()["ledger"].legend, "");
        let error = types_of("[types.backend]\nicon_svg = \"<g/>\"\n").unwrap_err();
        assert_eq!(error, r#"genetic.toml: type "backend": a type names its icon by "icon", a file beside genetic.toml"#);
    }

    #[test]
    fn the_picture_section_of_genetic_toml_turns_the_draw_io_diagram_on() {
        let folder = std::env::temp_dir().join(format!("genetic-project-picture-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(PROJECT_FILE);
        let found = |text: &str| {
            std::fs::write(&file, text).unwrap();
            Project::find(&home(), &folder, &folder)
        };
        let (on, off, none, unknown) =
            (found("[picture]\ndrawio = true\n"), found("[picture]\n"), found("[legend]\ntitle = \"Yard\"\n"), found("[picture]\nother = 1\n"));
        let uncredited = found("[picture]\ncredit = false\n");
        std::fs::remove_dir_all(&folder).ok();
        let credit = |project: &Project| project.settings().and_then(|table| table["render"].get("credit_text").cloned());
        // The credit stays unless the section turns it off: then its text is empty.
        assert_eq!((credit(on.as_ref().unwrap()), credit(off.as_ref().unwrap())), (None, None));
        assert_eq!(credit(&uncredited.unwrap()), Some(toml::Value::String(String::new())));
        assert!(on.unwrap().drawio());
        assert!(!off.unwrap().drawio() && !none.unwrap().drawio());
        // An unknown key of the section is an error that names the file, as in every section.
        let error = unknown.err().unwrap();
        assert!(error.starts_with(&format!("{}: unknown field `other`", file.display())), "{error}");
    }

    /// The tags a `genetic.toml` of this text gives.
    fn tags_of(text: &str) -> Result<Vec<SpecTag>, String> {
        let read: ProjectFile = toml::from_str(text).map_err(|error| error.message().to_string())?;
        read.tags()
    }

    /// A spec of this text with these project tags under its own, checked.
    fn spec_over(project: &[SpecTag], text: &str) -> crate::spec::DiagramSpec {
        let mut spec: crate::spec::DiagramSpec = serde_json::from_str(text).unwrap();
        spec.take_project_tags(project);
        crate::spec::validate_spec(&spec).unwrap();
        spec
    }

    #[test]
    fn the_tags_of_genetic_toml_stand_under_the_spec_tags() {
        let project = tags_of(concat!(
            "[tags.pub]\nlabel = \"public\"\ncolor = \"#0af\"\n[tags.night]\npicture = \"moon\"\n",
            "description = \"after dark\"\n[tags.spare]\nlabel = \"spare\"\n",
        ))
        .unwrap();
        // The project's tags in the order of the file, then the spec's own; a node names a project tag the spec does
        // not define; the spec's tag of a project id changes the fields it names.
        let spec = spec_over(&project, r#"{"tags":[{"id":"own","label":"own"},{"id":"night","label":"late","description":"after ten"}],
            "nodes":[{"id":"dock","name":"Dock","tags":["pub","own","night"]}]}"#);
        let ids: Vec<&str> = spec.tags.iter().map(|tag| tag.id.as_str()).collect();
        assert_eq!(ids, ["pub", "night", "spare", "own"]);
        let night = &spec.tags[1];
        assert_eq!((night.label.as_deref(), night.picture.as_deref(), night.description.as_deref()), (Some("late"), Some("moon"), Some("after ten")));
        assert_eq!(spec.tags[0].color.as_deref(), Some("#0af"));
        assert_eq!(spec.tags.iter().map(|tag| tag.of_project).collect::<Vec<_>>(), [true, false, true, false]);
        // A project tag no node carries is silent; a spec's own tag warns.
        assert!(crate::spec::field_warnings(&spec).is_empty());
        let spec = spec_over(&project, r#"{"tags":[{"id":"own","label":"own"}],"nodes":[{"id":"dock","name":"Dock"}]}"#);
        assert_eq!(crate::spec::field_warnings(&spec), ["tag own: no node carries it"]);
        // Without project tags the spec keeps its own; a Gantt chart takes none.
        let spec = spec_over(&[], r#"{"tags":[{"id":"own","label":"own"}],"nodes":[{"id":"dock","name":"Dock","tags":["own"]}]}"#);
        assert_eq!((spec.tags.len(), spec.tags[0].of_project), (1, false));
        let gantt = r#"{"kind":"gantt","nodes":[{"id":"a","name":"A","type":"planned","start":"2026-02-01","end":"2026-02-03"}]}"#;
        assert!(spec_over(&project, gantt).tags.is_empty());
        // A tag of the file is checked as a tag of a spec; an unknown field is an error.
        assert_eq!(tags_of("[tags.bare]\ndescription = \"no plate\"\n").unwrap_err(), "tag bare: needs a label or a picture");
        assert_eq!(tags_of("[tags.\"late night\"]\nlabel = \"late\"\n").unwrap_err(), "tag late night: an id has no spaces");
        assert!(tags_of("[tags.pub]\nlabel = \"public\"\ncolour = \"#0af\"\n").unwrap_err().starts_with("tag pub: unknown field `colour`"));
    }

    #[test]
    fn a_whole_word_has_no_letter_or_digit_beside_it() {
        assert!(whole_word("cube.js 0.3", "cube.js"));
        assert!(whole_word("cube.js 0.3", "cube"));
        assert!(!whole_word("cubes", "cube"));
        assert!(!whole_word("x2go", "go"));
        assert!(whole_word("go", "go"));
    }

    #[test]
    fn reads_picture_markup() {
        let picture = parse_picture(
            "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 48 24\"><!-- hull --><path d=\"M0 0\"/></svg>",
        )
        .unwrap();
        assert_eq!(picture.view_box, [0.0, 0.0, 48.0, 24.0]);
        assert_eq!(picture.content, "<path d=\"M0 0\"/>");
        assert!(parse_picture("<svg><path/></svg>").is_err());
        assert!(parse_picture("<svg viewBox=\"0 0 8 8\"><script/></svg>").is_err());
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_encode(b"M"), "TQ==");
    }

    #[test]
    fn decodes_what_it_encodes() {
        let json = r#"{"name":"Dock \"north\"","note":"]]> & <b>"}"#;
        for text in ["", "M", "Ma", "Man", json] {
            assert_eq!(base64_decode(&base64_encode(text.as_bytes())).as_deref(), Some(text.as_bytes()), "{text}");
        }
        assert_eq!(base64_decode("TWFu\nTQ==").as_deref(), Some(b"ManM".as_slice()));
        assert_eq!(base64_decode("TWF"), None);
        assert_eq!(base64_decode("TQ==TWFu"), None);
        assert_eq!(base64_decode("T!=="), None);
    }
}
