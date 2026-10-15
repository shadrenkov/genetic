//! The embedded font: `assets/fonts.css` holds one `@font-face` per subset of JetBrains Mono. A picture gets only
//! the subsets its text needs, and a short licence notice instead of the notes of the source file.

const FONTS_CSS: &str = include_str!("../assets/fonts.css");

/// What every picture says about the font it carries. The full licence text is in `assets/fonts-license.txt`.
const NOTICE: &str = "/* JetBrains Mono: Copyright 2020 The JetBrains Mono Project Authors \
(https://github.com/JetBrains/JetBrainsMono). Licensed under the SIL Open Font License 1.1: \
https://openfontlicense.org */";

/// One `@font-face` rule and the code points of its `unicode-range`.
struct Face<'a> {
    rule: &'a str,
    ranges: Vec<(u32, u32)>,
}

/// The rules of the source file. A rule ends at its first `}`: a data address holds none.
fn faces(css: &str) -> Vec<Face<'_>> {
    let mut faces = Vec::new();
    let mut rest = css;
    while let Some(start) = rest.find("@font-face") {
        let Some(end) = rest[start..].find('}') else { break };
        let rule = &rest[start..start + end + 1];
        faces.push(Face { rule, ranges: unicode_ranges(rule) });
        rest = &rest[start + end + 1..];
    }
    faces
}

/// `unicode-range: U+0400-045F, U+2116;` as pairs of first and last code point.
fn unicode_ranges(rule: &str) -> Vec<(u32, u32)> {
    let Some(start) = rule.find("unicode-range:") else { return Vec::new() };
    let list = &rule[start + "unicode-range:".len()..];
    let list = &list[..list.find(';').unwrap_or(list.len())];
    list.split(',')
        .filter_map(|part| {
            let part = part.trim().trim_start_matches("U+");
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            Some((u32::from_str_radix(first, 16).ok()?, u32::from_str_radix(last, 16).ok()?))
        })
        .collect()
}

/// The notice and the subsets that cover a character of `text`, one rule per line.
pub fn styles_for(text: &str) -> String {
    let mut out = String::from(NOTICE);
    for face in faces(FONTS_CSS) {
        let needed = text
            .chars()
            .any(|character| face.ranges.iter().any(|&(first, last)| (first..=last).contains(&(character as u32))));
        if needed {
            out.push('\n');
            out.extend(face.rule.lines().map(str::trim));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_of_every_face() {
        let faces = faces(FONTS_CSS);
        assert_eq!(faces.len(), 2);
        assert!(faces.iter().all(|face| !face.ranges.is_empty()));
        assert_eq!(unicode_ranges("x { unicode-range: U+0400-045F, U+2116; }"), vec![(0x400, 0x45F), (0x2116, 0x2116)]);
    }

    #[test]
    fn latin_text_takes_one_subset_and_cyrillic_text_two() {
        let latin = styles_for("Dock control · 42");
        assert_eq!(latin.matches("@font-face").count(), 1);
        assert!(latin.starts_with("/* JetBrains Mono: Copyright"));
        assert_eq!(styles_for("Док control").matches("@font-face").count(), 2);
    }
}
