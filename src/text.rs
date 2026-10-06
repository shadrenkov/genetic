//! Text sizes: line width, font fitting, node, relation, frame and legend labels.
//! The diagram font is monospaced (JetBrains Mono, embedded into the SVG), so line width is
//! character count × font size × WIDTH_PER_UNIT. Numbers follow Archify; sources are in docs/archify-map.md.

/// Character width per font size unit.
pub const WIDTH_PER_UNIT: f64 = 0.6;
/// Text padding from the node edges.
pub const NODE_TEXT_PADDING: f64 = 8.0;
/// Room for icons at the node edges: type on the left, brand on the right.
pub const NODE_ICON_INSET: f64 = 24.0;
/// Width the brand icon takes from the name.
pub const NODE_BRAND_RESERVE: f64 = 48.0;

#[derive(Debug, Clone, Copy)]
pub struct FontRange {
    pub preferred: f64,
    pub minimum: f64,
}

pub const NODE_NAME_FONT: FontRange = FontRange {
    preferred: 11.0,
    minimum: 8.0,
};
/// A description wraps by words; the font shrinks down to minimum only if it does not fit three lines.
pub const NODE_DESCRIPTION_FONT: FontRange = FontRange {
    preferred: 9.0,
    minimum: 8.0,
};
/// A node holds no more description lines.
pub const NODE_DESCRIPTION_MAX_LINES: usize = 3;
/// Description line step in pixels.
pub const NODE_DESCRIPTION_LINE_STEP: f64 = 10.0;
pub const NODE_TECHNOLOGY_FONT: FontRange = FontRange {
    preferred: 7.0,
    minimum: 6.0,
};

/// Relation label: font 8, plate 14 high, baseline 10 below the plate top.
pub const EDGE_LABEL_FONT: f64 = 8.0;
pub const EDGE_LABEL_HEIGHT: f64 = 14.0;
pub const EDGE_LABEL_BASELINE: f64 = 10.0;
/// Relation label line step: the label wraps by words onto at most EDGE_LABEL_MAX_LINES lines.
pub const EDGE_LABEL_LINE_STEP: f64 = 10.0;
pub const EDGE_LABEL_MAX_LINES: usize = 3;
/// Step badge: a fixed circle around a leading step number `N.` of a relation label, sized for two digits.
/// The plate gets extra room above the first line and between it and the next line.
pub const STEP_BADGE_RADIUS: f64 = 8.0;
pub const STEP_BADGE_TOP: f64 = 1.0;
pub const STEP_BADGE_GAP: f64 = 2.0;
/// The number in the circle is one size smaller than the label, so two digits keep air around them.
pub const STEP_BADGE_FONT: f64 = 7.0;
/// Gap between the circle and the rest of the first line.
pub const STEP_BADGE_TEXT_GAP: f64 = 3.0;
/// Distance from the baseline up to the centre of the digits: half the digit height of JetBrains Mono, 0.37 em.
pub const STEP_BADGE_RAISE_EM: f64 = 0.37;
/// The number is centred by its ink, not by its character cells. In JetBrains Mono the dot is a small mark in the
/// middle of its cell, so the ink of `N.` ends well before the last cell; measured ink bounds put the visual centre
/// 0.066 em left of the geometric one for one and two digits alike.
pub const STEP_NUMBER_SHIFT_EM: f64 = 0.066;

/// Shift of the number text to the right so that its visual centre lands on the circle centre, in pixels.
pub fn step_number_shift(font_size: f64) -> f64 {
    font_size * STEP_NUMBER_SHIFT_EM
}
/// Relation technology — the bottom label line in square brackets, font as for node technology.
pub const EDGE_TECHNOLOGY_FONT: f64 = NODE_TECHNOLOGY_FONT.preferred;
pub const EDGE_TECHNOLOGY_LINE_STEP: f64 = 9.0;

/// Frame title: font 9, plate 16 high, text inset 4 from the left.
pub const FRAME_TITLE_FONT: f64 = 9.0;
pub const FRAME_TITLE_HEIGHT: f64 = 16.0;
pub const FRAME_TITLE_INSET: f64 = 4.0;
/// Type icon of a typed frame: a square before the title text and the gap after it.
pub const FRAME_TITLE_MARK_SIZE: f64 = 11.0;
pub const FRAME_TITLE_MARK_GAP: f64 = 4.0;
/// Room the type icon adds to the title of a typed frame.
pub const FRAME_TITLE_MARK_ADVANCE: f64 = FRAME_TITLE_MARK_SIZE + FRAME_TITLE_MARK_GAP;
/// Frame title baseline below the plate top.
pub const FRAME_TITLE_BASELINE: f64 = FRAME_TITLE_FONT + 4.0;
/// Distance from the baseline up to the centre line of the title text: halfway between the middle of the capitals
/// (cap height 0.73 em of JetBrains Mono) and the middle of the lowercase letters (x-height 0.55 em).
pub const FRAME_TITLE_CENTRE_EM: f64 = 0.32;
/// Top of the type icon below the plate top: the icon centre lies on the centre line of the title text.
pub const FRAME_TITLE_MARK_TOP: f64 =
    FRAME_TITLE_BASELINE - FRAME_TITLE_CENTRE_EM * FRAME_TITLE_FONT - FRAME_TITLE_MARK_SIZE / 2.0;

/// Legend: title 12, labels 10, swatch 16 × 10.
pub const LEGEND_TITLE_FONT: f64 = 12.0;
pub const LEGEND_ITEM_FONT: f64 = 10.0;
pub const LEGEND_ADVANCE_PER_UNIT: f64 = 0.62;
pub const LEGEND_SWATCH_WIDTH: f64 = 16.0;
pub const LEGEND_SWATCH_HEIGHT: f64 = 10.0;
pub const LEGEND_SWATCH_GAP: f64 = 8.0;
pub const LEGEND_ITEM_GAP: f64 = 16.0;
pub const LEGEND_LINE_GAP: f64 = 22.0;
pub const LEGEND_TITLE_GAP: f64 = 20.0;

/// Width units of a line: a regular character is 1, a wide one (CJK, emoji) is 2, variation selectors do not count.
pub fn text_width_units(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut units = 0;
    for (index, &character) in chars.iter().enumerate() {
        let code = character as u32;
        if (0xfe00..=0xfe0f).contains(&code) {
            continue;
        }
        let next = chars
            .get(index + 1)
            .map(|&next_character| next_character as u32);
        units += match next {
            Some(0xfe0f) => 2,
            Some(0xfe0e) => 1,
            _ if is_fullwidth(code) => 2,
            _ => 1,
        };
    }
    units
}

/// Wide characters: the same ranges as in Archify (`renderers/shared/utils.mjs: FULLWIDTH_RE`).
fn is_fullwidth(code: u32) -> bool {
    const RANGES: &[(u32, u32)] = &[
        (0x1100, 0x115F),
        (0x231A, 0x231B),
        (0x2329, 0x232A),
        (0x23E9, 0x23EC),
        (0x23F0, 0x23F0),
        (0x23F3, 0x23F3),
        (0x25FD, 0x25FE),
        (0x2614, 0x2615),
        (0x2630, 0x2637),
        (0x2648, 0x2653),
        (0x267F, 0x267F),
        (0x268A, 0x268F),
        (0x2693, 0x2693),
        (0x26A1, 0x26A1),
        (0x26AA, 0x26AB),
        (0x26BD, 0x26BE),
        (0x26C4, 0x26C5),
        (0x26CE, 0x26CE),
        (0x26D4, 0x26D4),
        (0x26EA, 0x26EA),
        (0x26F2, 0x26F3),
        (0x26F5, 0x26F5),
        (0x26FA, 0x26FA),
        (0x26FD, 0x26FD),
        (0x2705, 0x2705),
        (0x270A, 0x270B),
        (0x2728, 0x2728),
        (0x274C, 0x274C),
        (0x274E, 0x274E),
        (0x2753, 0x2755),
        (0x2757, 0x2757),
        (0x2795, 0x2797),
        (0x27B0, 0x27B0),
        (0x27BF, 0x27BF),
        (0x2B1B, 0x2B1C),
        (0x2B50, 0x2B50),
        (0x2B55, 0x2B55),
        (0x2E80, 0xA4CF),
        (0xA960, 0xA97C),
        (0xAC00, 0xD7A3),
        (0xF900, 0xFAFF),
        (0xFE10, 0xFE19),
        (0xFE30, 0xFE6F),
        (0xFF01, 0xFF60),
        (0xFFE0, 0xFFE6),
        (0x16FE0, 0x18DFF),
        (0x1AFF0, 0x1AFFF),
        (0x1B000, 0x1B2FF),
        (0x1F000, 0x1FAFF),
        (0x20000, 0x3FFFD),
    ];
    RANGES
        .iter()
        .any(|&(low, high)| code >= low && code <= high)
}

/// Line width at a given font.
pub fn text_width(text: &str, font_size: f64) -> f64 {
    text_width_units(text) as f64 * font_size * WIDTH_PER_UNIT
}

/// The largest font no bigger than preferred at which the line fits the width; at least minimum.
pub fn fitted_font_size(text: &str, available_width: f64, fonts: FontRange) -> f64 {
    let units = text_width_units(text).max(1) as f64;
    let width_inside_padding = (available_width - NODE_TEXT_PADDING).max(1.0);
    let fitted = fonts
        .preferred
        .min(width_inside_padding / (units * WIDTH_PER_UNIT));
    fonts.minimum.max((fitted * 10.0).floor() / 10.0)
}

/// Description wrapped by words to a width: lines at the largest font that keeps them within
/// NODE_DESCRIPTION_MAX_LINES. None — does not fit even at the smallest font. A word longer than a line is cut.
pub fn wrap_description(text: &str, available_width: f64) -> Option<(Vec<String>, f64)> {
    let mut size = NODE_DESCRIPTION_FONT.preferred;
    loop {
        let lines = wrap_words(text, available_width, size);
        if lines.len() <= NODE_DESCRIPTION_MAX_LINES {
            return Some((lines, size));
        }
        if size <= NODE_DESCRIPTION_FONT.minimum {
            return None;
        }
        size = (size - 0.5).max(NODE_DESCRIPTION_FONT.minimum);
    }
}

fn wrap_words(text: &str, available_width: f64, size: f64) -> Vec<String> {
    let fits = |line: &str| text_width(line, size) <= available_width;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let joined = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if fits(&joined) {
            current = joined;
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        // A word wider than a line is cut by characters.
        for character in word.chars() {
            let longer = format!("{current}{character}");
            if !current.is_empty() && !fits(&longer) {
                lines.push(std::mem::take(&mut current));
                current.push(character);
            } else {
                current = longer;
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Width the description wraps into.
pub fn description_width(node_width: f64) -> f64 {
    (node_width - 2.0 * NODE_TEXT_PADDING).max(1.0)
}

/// A text line and its font. Multi-line text (node description) — lines separated by newlines.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TextLine {
    pub text: String,
    pub size: f64,
}

/// Node text in C4 style: name, description, technology in square brackets.
pub struct NodeText<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub technology: Option<&'a str>,
    pub has_icon: bool,
}

pub struct NodeLines {
    pub name: TextLine,
    pub description: Option<TextLine>,
    pub technology: Option<TextLine>,
}

/// Node lines with fonts fitted to the node width.
pub fn node_lines(node: &NodeText, node_width: f64) -> NodeLines {
    let name_width = if node.has_icon {
        (node_width - NODE_BRAND_RESERVE).max(1.0)
    } else {
        node_width
    };
    let line = |text: &str, width: f64, fonts: FontRange| TextLine {
        text: text.to_string(),
        size: fitted_font_size(text, width, fonts),
    };
    NodeLines {
        name: line(node.name, name_width, NODE_NAME_FONT),
        description: node
            .description
            .filter(|text| !text.trim().is_empty())
            .map(
                |text| match wrap_description(text, description_width(node_width)) {
                    Some((lines, size)) => TextLine {
                        text: lines.join("\n"),
                        size,
                    },
                    // Does not fit — the size check stops the build; here are the lines at the smallest font.
                    None => TextLine {
                        text: wrap_words(
                            text,
                            description_width(node_width),
                            NODE_DESCRIPTION_FONT.minimum,
                        )
                        .join("\n"),
                        size: NODE_DESCRIPTION_FONT.minimum,
                    },
                },
            ),
        technology: node
            .technology
            .filter(|text| !text.is_empty())
            .map(|text| line(&format!("[{text}]"), node_width, NODE_TECHNOLOGY_FONT)),
    }
}

/// Whether a node fits the width at the smallest fonts. The name does not run onto the edge icons.
pub fn node_fits_width(node: &NodeText, node_width: f64) -> bool {
    let lines = node_lines(node, node_width);
    let name_width = if node.has_icon {
        node_width - NODE_BRAND_RESERVE
    } else {
        node_width
    };
    if text_width(&lines.name.text, lines.name.size)
        > (node_width - 2.0 * NODE_ICON_INSET).min(name_width - NODE_TEXT_PADDING)
    {
        return false;
    }
    if let Some(line) = &lines.technology
        && text_width(&line.text, NODE_TECHNOLOGY_FONT.minimum) > node_width - NODE_TEXT_PADDING
    {
        return false;
    }
    description_fits(node, node_width)
}

/// Whether the node description fits NODE_DESCRIPTION_MAX_LINES lines at this width.
pub fn description_fits(node: &NodeText, node_width: f64) -> bool {
    node.description
        .is_none_or(|text| wrap_description(text, description_width(node_width)).is_some())
}

/// Leading step number of a label line: one or two digits and a dot, followed by a space or nothing.
pub fn step_number(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = line[digits..].strip_prefix('.')?;
    ((1..=2).contains(&digits) && (rest.is_empty() || rest.starts_with(' '))).then(|| &line[..=digits])
}

/// First line with a badge split into the step number and the rest after it.
pub fn split_step(line: &str) -> Option<(&str, &str)> {
    let number = step_number(line)?;
    Some((number, line[number.len()..].trim_start()))
}

/// Width of a first line with a badge, in pixels: the circle, a gap and the rest of the line.
pub fn step_line_width(rest: &str, font_size: f64) -> f64 {
    2.0 * STEP_BADGE_RADIUS
        + if rest.is_empty() { 0.0 } else { STEP_BADGE_TEXT_GAP + text_width(rest, font_size) }
}

/// Relation label plate width in pixels.
pub fn edge_label_width(text: &str) -> f64 {
    30f64.max(text_width_units(text) as f64 * 4.8 + 10.0)
}

/// Relation label variant: text lines, technology, plate size in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeLabelShape {
    pub lines: Vec<String>,
    pub technology: Option<String>,
    pub width: f64,
    pub height: f64,
}

/// Relation technology line: `[technology]`.
pub fn edge_technology_line(technology: &str) -> String {
    format!("[{technology}]")
}

/// Relation label variants: text on one, two and three lines wrapped by words. Lines are balanced:
/// the wrap is chosen to make the longest line shortest. A variant with more lines stays
/// only if it is narrower than the previous one. Technology is always the bottom line. Words are not cut.
/// With `step_badges`, a label starting with a step number is wider and taller by the badge.
pub fn edge_label_shapes(
    text: Option<&str>,
    technology: Option<&str>,
    step_badges: bool,
) -> Vec<EdgeLabelShape> {
    let technology = technology
        .map(str::trim)
        .filter(|technology| !technology.is_empty())
        .map(edge_technology_line);
    let technology_width = technology
        .as_deref()
        .map_or(0.0, |line| text_width(line, EDGE_TECHNOLOGY_FONT) + 10.0);
    let words: Vec<&str> = text.map_or(Vec::new(), |text| text.split_whitespace().collect());
    let shape = |lines: Vec<String>| {
        let badge = lines
            .first()
            .and_then(|line| split_step(line))
            .filter(|_| step_badges)
            .map(|(_, rest)| 30f64.max(step_line_width(rest, EDGE_LABEL_FONT) + 10.0));
        let width = lines
            .iter()
            .enumerate()
            .map(|(index, line)| match (index, badge) {
                (0, Some(width)) => width,
                _ => edge_label_width(line),
            })
            .fold(30f64.max(technology_width), f64::max);
        let height = badge.map_or(0.0, |_| STEP_BADGE_TOP + STEP_BADGE_GAP) + EDGE_LABEL_HEIGHT - EDGE_LABEL_LINE_STEP
            + lines.len() as f64 * EDGE_LABEL_LINE_STEP
            + if technology.is_some() {
                EDGE_TECHNOLOGY_LINE_STEP
            } else {
                0.0
            };
        EdgeLabelShape {
            lines,
            technology: technology.clone(),
            width,
            height,
        }
    };
    if words.is_empty() {
        return if technology.is_some() {
            vec![shape(Vec::new())]
        } else {
            Vec::new()
        };
    }
    let mut shapes: Vec<EdgeLabelShape> = Vec::new();
    for count in 1..=EDGE_LABEL_MAX_LINES.min(words.len()) {
        let candidate = shape(balanced_lines(&words, count));
        if shapes
            .last()
            .is_none_or(|previous| candidate.width < previous.width - 1e-9)
        {
            shapes.push(candidate);
        }
    }
    shapes
}

/// Words in count consecutive lines with the shortest longest line. Few words, exhaustive search.
fn balanced_lines(words: &[&str], count: usize) -> Vec<String> {
    let line = |from: usize, to: usize| words[from..to].join(" ");
    let units = |from: usize, to: usize| text_width_units(&line(from, to));
    let n = words.len();
    let mut best: Option<(usize, Vec<usize>)> = None;
    let mut consider = |breaks: Vec<usize>| {
        let mut bounds = vec![0];
        bounds.extend(&breaks);
        bounds.push(n);
        let widest = bounds
            .windows(2)
            .map(|pair| units(pair[0], pair[1]))
            .max()
            .unwrap_or(0);
        if best.as_ref().is_none_or(|(width, _)| widest < *width) {
            best = Some((widest, breaks));
        }
    };
    match count {
        1 => consider(Vec::new()),
        2 => (1..n).for_each(|first| consider(vec![first])),
        _ => {
            for first in 1..n {
                for second in first + 1..n {
                    consider(vec![first, second]);
                }
            }
        }
    }
    let (_, breaks) = best.expect("a wrap variant exists");
    let mut bounds = vec![0];
    bounds.extend(breaks);
    bounds.push(n);
    bounds
        .windows(2)
        .map(|pair| line(pair[0], pair[1]))
        .collect()
}

/// Frame title plate width in pixels.
pub fn frame_title_width(text: &str) -> f64 {
    30f64.max(text_width(text, FRAME_TITLE_FONT) + 10.0)
}

/// Legend item width: swatch, gap, label.
pub fn legend_item_width(text: &str) -> f64 {
    (LEGEND_SWATCH_WIDTH
        + LEGEND_SWATCH_GAP
        + text_width_units(text) as f64 * LEGEND_ITEM_FONT * LEGEND_ADVANCE_PER_UNIT)
        .ceil()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_wide_characters_twice() {
        assert_eq!(text_width_units("API"), 3);
        assert_eq!(text_width_units("café"), 4);
        assert_eq!(text_width_units("中文"), 4);
    }

    #[test]
    fn shrinks_font_to_fit_and_stops_at_minimum() {
        assert_eq!(fitted_font_size("API", 216.0, NODE_NAME_FONT), 11.0);
        let long = "a".repeat(60);
        assert_eq!(fitted_font_size(&long, 216.0, NODE_NAME_FONT), 8.0);
        assert!(fitted_font_size(&"a".repeat(35), 216.0, NODE_NAME_FONT) < 11.0);
    }

    #[test]
    fn edge_label_width_matches_archify_rule() {
        assert_eq!(edge_label_width("1. calls"), 8.0 * 4.8 + 10.0);
        assert_eq!(edge_label_width("a"), 30.0);
    }

    #[test]
    fn edge_label_wraps_into_narrower_lines_with_technology_below() {
        let shapes = edge_label_shapes(Some("reads customer cards in batches"), Some("Kafka"), true);
        assert_eq!(shapes.len(), 3);
        assert_eq!(shapes[0].lines, vec!["reads customer cards in batches"]);
        assert_eq!(
            shapes[1].lines,
            vec!["reads customer", "cards in batches"]
        );
        assert_eq!(shapes[2].lines.len(), 3);
        assert!(shapes[1].width < shapes[0].width && shapes[2].width < shapes[1].width);
        assert!(
            shapes
                .iter()
                .all(|shape| shape.technology.as_deref() == Some("[Kafka]"))
        );
        assert_eq!(
            shapes[1].height,
            4.0 + 2.0 * EDGE_LABEL_LINE_STEP + EDGE_TECHNOLOGY_LINE_STEP
        );
        assert_eq!(edge_label_shapes(Some("call"), None, true).len(), 1);
        assert_eq!(
            edge_label_shapes(Some("call"), None, true)[0].height,
            EDGE_LABEL_HEIGHT
        );
        assert_eq!(edge_label_shapes(None, Some("gRPC"), true)[0].lines.len(), 0);
        assert!(edge_label_shapes(None, None, true).is_empty());
    }

    #[test]
    fn step_badge_takes_room_only_for_a_leading_number() {
        assert_eq!(step_number("2. request"), Some("2."));
        assert_eq!(step_number("12."), Some("12."));
        assert_eq!(step_number("123. x"), None);
        assert_eq!(step_number("2.5 GB"), None);
        assert_eq!(step_number("v2. x"), None);
        let plain = &edge_label_shapes(Some("2. request"), None, false)[0];
        let badged = &edge_label_shapes(Some("2. request"), None, true)[0];
        assert_eq!(badged.height, plain.height + STEP_BADGE_TOP + STEP_BADGE_GAP);
        assert_eq!(badged.width, 2.0 * STEP_BADGE_RADIUS + STEP_BADGE_TEXT_GAP + 7.0 * 4.8 + 10.0);
        assert_eq!(edge_label_shapes(Some("request"), None, true)[0].height, EDGE_LABEL_HEIGHT);
    }

    #[test]
    fn description_wraps_by_words_into_three_lines_at_most() {
        let width = description_width(264.0);
        let (lines, size) = wrap_description("metamodel editor", width).unwrap();
        assert_eq!(lines, vec!["metamodel editor"]);
        assert_eq!(size, NODE_DESCRIPTION_FONT.preferred);
        let long =
            "accepts metamodel edits, stores package versions and deploys the model to a stand";
        let (lines, _) = wrap_description(long, width).unwrap();
        assert!(lines.len() > 1 && lines.len() <= NODE_DESCRIPTION_MAX_LINES);
        assert_eq!(lines.join(" "), long);
        for line in &lines {
            assert!(text_width(line, NODE_DESCRIPTION_FONT.preferred) <= width);
        }
        assert!(wrap_description(&long.repeat(3), width).is_none());
    }
}
