//! Node brand icons: a `<name>.svg` or `<name>.png` file in the icon folder given by the caller.
//! The icon is embedded into the SVG as a data URI: the picture needs no network and no neighbouring files.

use std::path::{Path, PathBuf};

const ICON_EXTENSIONS: [(&str, &str); 3] = [
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
];

pub struct IconFolder {
    folder: Option<PathBuf>,
}

impl IconFolder {
    pub fn new(folder: Option<&Path>) -> IconFolder {
        IconFolder {
            folder: folder.map(Path::to_path_buf),
        }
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
    fn encodes_base64() {
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_encode(b"M"), "TQ==");
    }
}
