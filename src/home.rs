//! Engine home folder: node types `node.types.toml` with their icon files and brands `assets/brands/`.
//! Node pictures are not kept here: they lie in the folder `pictures` beside the spec.
//! The engine reads them from disk on every run. The `--home` flag sets the folder; without it the engine looks
//! for `node.types.toml` next to the binary and up the directory tree.

use crate::icons::IconFolder;
use crate::settings::NodeTypeStyle;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const NODE_TYPES_FILE: &str = "node.types.toml";
/// Folder of node pictures, beside the spec file.
const PICTURE_FOLDER: &str = "pictures";

pub type NodeTypes = BTreeMap<String, NodeTypeStyle>;

pub struct Home {
    root: PathBuf,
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

    /// Product brands: `<name>.svg` or `<name>.png` icons. Node pictures `<name>.svg` are not the engine's: they
    /// lie in the folder `pictures` beside the spec that names them.
    pub fn brands(&self, spec_file: &Path) -> IconFolder {
        let beside = spec_file.parent().unwrap_or(Path::new(""));
        IconFolder::new(Some(&self.root.join("assets/brands"))).with_pictures(&beside.join(PICTURE_FOLDER))
    }

    /// Node types of the engine folder, overlaid by the caller's file if given; each type's icon is read
    /// from the file its `icon` field names.
    pub fn node_types(&self, overrides_file: Option<&Path>) -> Result<NodeTypes, String> {
        let mut merged = read_types(&self.root.join(NODE_TYPES_FILE))?;
        if let Some(file) = overrides_file {
            crate::settings::merge_tables(&mut merged, read_types(file)?);
        }
        let mut types: NodeTypes = toml::Value::Table(merged)
            .try_into()
            .map_err(|error| format!("{NODE_TYPES_FILE}: {error}"))?;
        for (name, style) in &mut types {
            let file = Path::new(&style.icon);
            let text = std::fs::read_to_string(file)
                .map_err(|error| format!("icon of type {name}: {}: {error}", file.display()))?;
            style.icon_svg = svg_content(&text)
                .ok_or_else(|| format!("{}: no <svg>…</svg> markup", file.display()))?
                .to_string();
        }
        Ok(types)
    }
}

/// Node types file with every relative `icon` path resolved against the file's folder.
fn read_types(file: &Path) -> Result<toml::Table, String> {
    let mut table: toml::Table = std::fs::read_to_string(file)
        .map_err(|error| format!("{}: {error}", file.display()))?
        .parse()
        .map_err(|error| format!("{}: {error}", file.display()))?;
    let folder = file.parent().unwrap_or(Path::new("."));
    for (_, section) in table.iter_mut() {
        if let Some(toml::Value::String(icon)) = section.get_mut("icon") {
            let resolved = folder.join(icon.as_str()).to_string_lossy().into_owned();
            *icon = resolved;
        }
    }
    Ok(table)
}

/// Markup inside the root `<svg …>`: the renderer puts it into the icon square.
fn svg_content(text: &str) -> Option<&str> {
    let start = text.find("<svg")?;
    let open_end = start + text[start..].find('>')? + 1;
    let close = text.rfind("</svg>")?;
    (close >= open_end).then(|| text[open_end..close].trim())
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
        let strokes: std::collections::HashSet<&str> =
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
}
