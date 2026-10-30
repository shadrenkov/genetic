//! Node brand icons: a `<name>.svg` or `<name>.png` file in the icon folder given by the caller.
//! The icon is embedded into the SVG as a data URI: the picture needs no network and no neighbouring files.
//! Node pictures: a `<name>.svg` file in the picture folder. Its markup is embedded as it is, so it uses the
//! style variables of the diagram and follows the theme.

use std::path::{Path, PathBuf};

const ICON_EXTENSIONS: [(&str, &str); 3] = [
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
];

pub struct IconFolder {
    folder: Option<PathBuf>,
    pictures: Option<PathBuf>,
}

/// A node picture: the view box of its file and the markup inside the root element.
pub struct Picture {
    pub view_box: [f64; 4],
    pub content: String,
}

impl IconFolder {
    pub fn new(folder: Option<&Path>) -> IconFolder {
        IconFolder {
            folder: folder.map(Path::to_path_buf),
            pictures: None,
        }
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
        for container in &spec.containers {
            if let Some(name) = &container.picture {
                self.picture(name).map_err(|error| format!("container {}: picture {name}: {error}", container.id))?;
            }
        }
        Ok(())
    }

    /// Data URI of the icon, or None when the folder or the file is missing.
    pub fn data_uri(&self, icon: &str) -> Option<String> {
        let folder = self.folder.as_ref()?;
        ICON_EXTENSIONS.iter().find_map(|(extension, media_type)| {
            let bytes = std::fs::read(folder.join(format!("{icon}.{extension}"))).ok()?;
            Some(format!(
                "data:{media_type};base64,{}",
                base64_encode(&bytes)
            ))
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

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(triple >> 18 & 63) as usize] as char);
        out.push(ALPHABET[(triple >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(triple & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
