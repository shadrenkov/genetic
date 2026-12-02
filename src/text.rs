//! Text sizes: line width, font fitting, node, relation, frame and legend labels.
//! The diagram font is monospaced (JetBrains Mono, embedded into the SVG), so line width is
//! character count × font size × WIDTH_PER_UNIT. Numbers follow Archify; see THIRD_PARTY_NOTICES.md.

/// Character width per font size unit.
pub const WIDTH_PER_UNIT: f64 = 0.6;
/// Two widths of text closer than this are one width: the noise of float sums.
const WIDTH_NOISE: f64 = 1e-9;
/// Text padding from the node edges.
pub const NODE_TEXT_PADDING: f64 = 8.0;
/// Room for icons at the node edges: type on the left, brand on the right.
pub const NODE_ICON_INSET: f64 = 24.0;
/// Width the brand icon takes from the name.
pub const NODE_BRAND_RESERVE: f64 = 48.0;
/// Node picture: a square in the left part of the node, this far from the left, top and bottom edges of the node
/// and from the text.
pub const NODE_PICTURE_PAD: f64 = 8.0;
/// The drawing stands this far inside the picture square, so its top is level with the top of the letters of the
/// node name. The square itself keeps its size: the text beside it does not move.
pub const NODE_PICTURE_INSET: f64 = 6.0;

/// Side of the picture square of a node this high.
pub fn picture_side(node_height: f64) -> f64 {
    node_height - 2.0 * NODE_PICTURE_PAD
}

/// Width the text of a node keeps beside its picture. The text starts one pad after the picture and is fitted
/// like the text of a node this wide, so the same pad is left at the right edge.
pub fn width_beside_picture(node_width: f64, node_height: f64) -> f64 {
    (node_width - picture_side(node_height) - 3.0 * NODE_PICTURE_PAD).max(1.0)
}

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
/// A node holds no more description lines under a name of one line; a name that takes two lines leaves one fewer.
pub const NODE_DESCRIPTION_MAX_LINES: usize = 3;
/// Gap between the two lines of a name, added to its font size.
pub const NODE_NAME_LINE_GAP: f64 = 2.0;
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
/// Step badge: a leading step number `N.` of a relation label is drawn as the number alone on a filled plate.
/// The plate stands inside the first line: the label is no taller for it, and the line is as wide as the plate,
/// a gap and the rest of the text.
pub const STEP_PLATE_HEIGHT: f64 = 9.0;
pub const STEP_PLATE_CORNER: f64 = 2.5;
/// The number on the plate is a little smaller than the label, so it keeps air above and below.
pub const STEP_BADGE_FONT: f64 = 7.5;
/// Gap between the plate and the rest of the first line.
pub const STEP_BADGE_TEXT_GAP: f64 = 3.0;
/// Distance from the baseline up to the centre of the digits: half the digit height of JetBrains Mono, 0.37 em.
pub const STEP_BADGE_RAISE_EM: f64 = 0.37;
/// The plate is sized by the ink of the digits: their advance widths without the side bearings of the first and the
/// last digit, 0.12 em together, plus STEP_PLATE_PADDING on each side. One digit gives a square.
pub const STEP_NUMBER_BLANK_EM: f64 = 0.12;
pub const STEP_PLATE_PADDING: f64 = 2.6;

/// Width of the plate under a step number of this many digits, in pixels.
pub fn step_plate_width(digits: &str) -> f64 {
    let ink = (digits.chars().count() as f64 * WIDTH_PER_UNIT - STEP_NUMBER_BLANK_EM) * STEP_BADGE_FONT;
    (ink + 2.0 * STEP_PLATE_PADDING).max(STEP_PLATE_HEIGHT)
}
/// Relation technology — the bottom label line in square brackets, font as for node technology.
pub const EDGE_TECHNOLOGY_FONT: f64 = NODE_TECHNOLOGY_FONT.preferred;
pub const EDGE_TECHNOLOGY_LINE_STEP: f64 = 9.0;

/// The dotted underline of each line of the label of a relation with a hint: its distance below the baseline, in
/// ems of the label: under the descenders.
pub const HINT_UNDERLINE_DROP_EM: f64 = 0.3;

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
/// The top of a swatch stands this far above the baseline of its label.
pub const LEGEND_SWATCH_RISE: f64 = 9.0;
pub const LEGEND_ITEM_GAP: f64 = 16.0;
pub const LEGEND_LINE_GAP: f64 = 22.0;
pub const LEGEND_TITLE_GAP: f64 = 20.0;
/// The sample of a relation line in the legend: at least this long, and a bare piece this long between its heads.
pub const LEGEND_LINE_LENGTH: f64 = 28.0;
pub const LEGEND_LINE_BARE: f64 = 8.0;
/// The bare piece of the sample of a dashed or a dotted line holds this many periods of its dashes at least.
pub const LEGEND_LINE_DASHES: f64 = 2.0;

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

/// The largest font no bigger than preferred at which the line is no wider than the room. None — it does not fit
/// even at minimum.
fn font_within(text: &str, room: f64, fonts: FontRange) -> Option<f64> {
    let units = text_width_units(text).max(1) as f64;
    let size = fonts
        .preferred
        .min((room / (units * WIDTH_PER_UNIT) * 10.0).floor() / 10.0);
    (size >= fonts.minimum).then_some(size)
}

/// Description wrapped by words to a width: lines at the largest font no bigger than `largest` that keeps them
/// within `max_lines`. None — does not fit even at the smallest font. A word longer than a line is cut.
pub fn wrap_description(
    text: &str,
    available_width: f64,
    max_lines: usize,
    largest: f64,
) -> Option<(Vec<String>, f64)> {
    let mut size = NODE_DESCRIPTION_FONT
        .preferred
        .min(largest)
        .max(NODE_DESCRIPTION_FONT.minimum);
    loop {
        let lines = wrap_words(text, available_width, size);
        if lines.len() <= max_lines {
            return Some((lines, size));
        }
        if size <= NODE_DESCRIPTION_FONT.minimum {
            return None;
        }
        size = (size - 0.5).max(NODE_DESCRIPTION_FONT.minimum);
    }
}

/// Words in lines no wider than `available_width`, each line as full as it goes; a word longer than a line is cut.
pub(crate) fn wrap_words(text: &str, available_width: f64, size: f64) -> Vec<String> {
    wrap_words_indented(text, available_width, 0.0, size)
}

/// Words in lines as `wrap_words` lays them, the first line `indent` narrower: something stands before it.
pub(crate) fn wrap_words_indented(text: &str, available_width: f64, indent: f64, size: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let fits = |lines: &Vec<String>, line: &str| {
        text_width(line, size) <= available_width - if lines.is_empty() { indent } else { 0.0 }
    };
    let mut current = String::new();
    for word in text.split_whitespace() {
        let joined = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if fits(&lines, &joined) {
            current = joined;
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        // A word wider than a line is cut by characters.
        for character in word.chars() {
            let longer = format!("{current}{character}");
            if !current.is_empty() && !fits(&lines, &longer) {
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

/// The start of a line that fits the room together with an ellipsis after it.
fn cut_with_ellipsis(text: &str, room: f64, size: f64) -> String {
    let mut kept = text.to_string();
    loop {
        let end = kept.trim_end_matches(|character: char| {
            character.is_whitespace() || ",.;:-–—/_(".contains(character)
        });
        let line = format!("{end}…");
        if kept.is_empty() || text_width(&line, size) <= room {
            return line;
        }
        kept.pop();
    }
}

/// Places a name may break at: a space, which goes away, and the characters `-`, `/` and `_`, which stay at the
/// end of the first line. Each place is the two lines it gives.
fn name_breaks(name: &str) -> Vec<(&str, &str)> {
    name.char_indices()
        .filter_map(|(index, character)| {
            let after = index + character.len_utf8();
            let (first, second) = if character.is_whitespace() {
                (name[..index].trim_end(), name[after..].trim_start())
            } else if "-/_".contains(character) {
                (&name[..after], &name[after..])
            } else {
                return None;
            };
            (!first.is_empty() && !second.is_empty() && !second.starts_with(char::is_whitespace))
                .then_some((first, second))
        })
        .collect()
}

/// A name on two lines of the most equal width, at the largest font that fits the room. None — no place to break
/// at, or the wider line does not fit even at the smallest font.
fn wrap_name(name: &str, room: f64) -> Option<(Vec<String>, f64)> {
    let wider = |lines: &(&str, &str)| text_width_units(lines.0).max(text_width_units(lines.1));
    let (first, second) = name_breaks(name).into_iter().min_by_key(wider)?;
    let longer = if text_width_units(first) >= text_width_units(second) {
        first
    } else {
        second
    };
    let size = font_within(longer, room, NODE_NAME_FONT)?;
    Some((vec![first.to_string(), second.to_string()], size))
}

/// A name that fits no two lines, at the smallest font: the first line as long as the room lets it, the second
/// one cut, with an ellipsis.
fn cut_name(name: &str, room: f64) -> Vec<String> {
    let size = NODE_NAME_FONT.minimum;
    let fits = |line: &str| text_width(line, size) <= room;
    let (first, rest) = match name_breaks(name)
        .into_iter()
        .filter(|(first, _)| fits(first))
        .next_back()
    {
        Some(lines) => lines,
        // No break within the room: the name is cut by characters.
        None => {
            let end = name
                .char_indices()
                .map(|(index, character)| index + character.len_utf8())
                .take_while(|&end| fits(&name[..end]))
                .last()
                .unwrap_or(name.chars().next().map_or(0, char::len_utf8));
            (&name[..end], &name[end..])
        }
    };
    vec![first.to_string(), cut_with_ellipsis(rest, room, size)]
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
    /// The node has a picture: the width given with the text is the one left beside it.
    pub has_picture: bool,
}

pub struct NodeLines {
    pub name: TextLine,
    pub description: Option<TextLine>,
    pub technology: Option<TextLine>,
    /// The name and the description fit as they are: the name on one line, the description on its three.
    pub plain: bool,
    /// The name fits no two lines and ends with an ellipsis.
    pub name_cut: bool,
    /// The description fits no lines left under the name and ends with an ellipsis.
    pub description_cut: bool,
}

/// Width of the name's line: the name does not run onto the edge icons. A node with a picture has no type icon:
/// the picture stands in for it.
fn name_room(node: &NodeText, node_width: f64) -> f64 {
    let name_width = if node.has_icon {
        node_width - NODE_BRAND_RESERVE
    } else {
        node_width
    };
    if node.has_picture {
        name_width - NODE_TEXT_PADDING
    } else {
        (node_width - 2.0 * NODE_ICON_INSET).min(name_width - NODE_TEXT_PADDING)
    }
}

/// What a name may do before its node grows wider: the lines it may take and the smallest font it may have.
/// A node "fits" a width while its name keeps to this and its description has the lines the name leaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NameFit {
    pub lines: usize,
    pub smallest_font: f64,
}

/// The name on one line at its preferred font: the node grows wider for anything else.
pub const NAME_ON_ONE_LINE: NameFit = NameFit { lines: 1, smallest_font: NODE_NAME_FONT.preferred };

/// A name that is not plain, placed by a rule that lets it wrap or shrink before the node widens. In the order
/// of preference: one line at the preferred font, in the room a name that is not plain has; two lines at the
/// preferred font; one line at a smaller font; two lines at a smaller font. Two lines stand only over a
/// description that fits the lines they leave, and no font is smaller than the rule lets it be. None — the rule
/// gives nothing at this width.
fn fitted_name(node: &NodeText, room: f64, description_room: f64, fit: NameFit) -> Option<TextLine> {
    let fonts = FontRange { preferred: NODE_NAME_FONT.preferred, minimum: fit.smallest_font.clamp(NODE_NAME_FONT.minimum, NODE_NAME_FONT.preferred) };
    let one = font_within(node.name, room, fonts).map(|size| TextLine { text: node.name.to_string(), size });
    let description = node.description.filter(|text| !text.trim().is_empty());
    let two = wrap_name(node.name, room)
        .filter(|_| fit.lines >= 2)
        .filter(|(_, size)| *size >= fonts.minimum)
        .filter(|(_, size)| description.is_none_or(|text| wrap_description(text, description_room, NODE_DESCRIPTION_MAX_LINES - 1, *size).is_some()))
        .map(|(lines, size)| TextLine { text: lines.join("\n"), size });
    let full = |line: &Option<TextLine>| line.as_ref().is_some_and(|line| line.size == fonts.preferred);
    match (full(&one), full(&two)) {
        (true, _) => one,
        (false, true) => two,
        (false, false) => one.or(two),
    }
}

/// Node lines with fonts fitted to the node width. A name too long for one line gets a smaller font, then two
/// lines; the description is never larger than the name and has the lines the name leaves. What still does not
/// fit is cut: first the description, and a name that fits no two lines by itself.
/// `fit` — what the name may do before the node counts as too narrow. With a rule that lets a name wrap or
/// shrink, the name does so first, in the order of `fitted_name`, and `plain` says that the node fits the width
/// by the rule.
pub fn node_lines(node: &NodeText, node_width: f64, fit: NameFit) -> NodeLines {
    let name_width = if node.has_icon {
        (node_width - NODE_BRAND_RESERVE).max(1.0)
    } else {
        node_width
    };
    let line = |text: &str, width: f64, fonts: FontRange| TextLine {
        text: text.to_string(),
        size: fitted_font_size(text, width, fonts),
    };
    let whole = line(node.name, name_width, NODE_NAME_FONT);
    let plain_name = text_width(&whole.text, whole.size) <= name_room(node, node_width);
    let room = name_room(node, node_width);
    let mut name_cut = false;
    let fitted = if plain_name || fit == NAME_ON_ONE_LINE { None } else { fitted_name(node, room, description_width(node_width), fit) };
    let by_rule = fitted.is_some();
    let name = if plain_name {
        whole
    } else if let Some(name) = fitted {
        name
    } else if let Some(size) = font_within(node.name, room, NODE_NAME_FONT) {
        TextLine { size, ..whole }
    } else if let Some((lines, size)) = wrap_name(node.name, room) {
        TextLine {
            text: lines.join("\n"),
            size,
        }
    } else {
        name_cut = true;
        TextLine {
            text: cut_name(node.name, room).join("\n"),
            size: NODE_NAME_FONT.minimum,
        }
    };
    let description_lines = NODE_DESCRIPTION_MAX_LINES + 1 - name.text.lines().count();
    let width = description_width(node_width);
    let mut description_cut = false;
    let description = node
        .description
        .filter(|text| !text.trim().is_empty())
        .map(
            |text| match wrap_description(text, width, description_lines, name.size) {
                Some((lines, size)) => TextLine {
                    text: lines.join("\n"),
                    size,
                },
                None => {
                    description_cut = true;
                    let size = NODE_DESCRIPTION_FONT.minimum;
                    let mut lines = wrap_words(text, width, size);
                    let rest = lines.split_off(description_lines - 1).join(" ");
                    lines.push(cut_with_ellipsis(&rest, width, size));
                    TextLine {
                        text: lines.join("\n"),
                        size,
                    }
                }
            },
        );
    NodeLines {
        name,
        description,
        technology: node
            .technology
            .filter(|text| !text.is_empty())
            .map(|text| line(&format!("[{text}]"), node_width, NODE_TECHNOLOGY_FONT)),
        plain: (plain_name && description_fits(node, node_width)) || (by_rule && !description_cut),
        name_cut,
        description_cut,
    }
}

/// Table of a node: one font for every table of a diagram, the step of its rows, its distance from the left and
/// right edges of the node, the least gap between two columns, the room from the rule down to
/// the top of the first row; the room under the last row is the model's (`sizes.content_bottom_pixels`).
pub const NODE_TABLE_FONT: f64 = 8.0;
pub const NODE_TABLE_LINE_STEP: f64 = 12.0;
pub const NODE_TABLE_PADDING: f64 = 10.0;
pub const NODE_TABLE_COLUMN_GAP: f64 = 10.0;
#[cfg(test)]
pub const NODE_TABLE_RULE_GAP: f64 = 5.0;
/// Room under the name and the description of a node: with a technology line, and of a table node without one.
pub const NODE_TECHNOLOGY_ROOM: f64 = 15.0;
pub const NODE_TABLE_TOP_ROOM: f64 = 4.0;

/// Table of a node laid out in a node of some width.
#[derive(Debug, Clone, PartialEq)]
pub struct TableLayout {
    /// Height of the top block — the name, the description and the technology; the rule lies under it.
    pub top_height: f64,
    /// Left edge of every column, from the left edge of the node.
    pub columns: Vec<f64>,
    /// Rows padded to the longest one, their cells cut to the columns.
    pub rows: Vec<Vec<String>>,
    /// A cell did not fit the node and ends with an ellipsis.
    pub cut: bool,
}

/// A piece of a table cell drawn in one weight.
#[derive(Debug, Clone, PartialEq)]
pub struct CellRun {
    pub text: String,
    pub bold: bool,
}

const BOLD_OPEN: &str = "<b>";
const BOLD_CLOSE: &str = "</b>";

/// A table cell as its runs: the text between `<b>` and `</b>` is bold, the tags themselves are not text. Any
/// other `<…>` is plain text. A tag without its pair and a `<b>` inside a `<b>` are errors.
pub fn cell_runs(cell: &str) -> Result<Vec<CellRun>, String> {
    let mut runs: Vec<CellRun> = Vec::new();
    let (mut rest, mut bold) = (cell, false);
    while !rest.is_empty() {
        let next = match (rest.find(BOLD_OPEN), rest.find(BOLD_CLOSE)) {
            (Some(open), Some(close)) => Some(open.min(close)),
            (open, close) => open.or(close),
        };
        let end = next.unwrap_or(rest.len());
        if end > 0 {
            runs.push(CellRun {
                text: rest[..end].to_string(),
                bold,
            });
        }
        rest = &rest[end..];
        if let Some(after) = rest.strip_prefix(BOLD_OPEN) {
            if bold {
                return Err(format!("the cell \"{cell}\" has a <b> inside a <b>"));
            }
            (rest, bold) = (after, true);
        } else if let Some(after) = rest.strip_prefix(BOLD_CLOSE) {
            if !bold {
                return Err(format!("the cell \"{cell}\" has a </b> without a <b> before it"));
            }
            (rest, bold) = (after, false);
        }
    }
    if bold {
        return Err(format!("the cell \"{cell}\" has a <b> without a </b> after it"));
    }
    Ok(runs)
}

/// The text of a table cell as it is seen: without the bold tags. A cell with a broken tag is its own text.
pub fn cell_text(cell: &str) -> String {
    if !cell.contains('<') {
        return cell.to_string();
    }
    match cell_runs(cell) {
        Ok(runs) => runs.into_iter().map(|run| run.text).collect(),
        Err(_) => cell.to_string(),
    }
}

/// A table cell cut to a column this many width units wide: the characters seen are cut, the bold runs keep
/// their tags, and the ellipsis takes the weight of the run it ends.
fn cut_cell(cell: &str, units: usize) -> String {
    let room = units as f64 * NODE_TABLE_FONT * WIDTH_PER_UNIT;
    let runs = match cell_runs(cell) {
        Ok(runs) if runs.iter().any(|run| run.bold) => runs,
        _ => return cut_with_ellipsis(cell, room, NODE_TABLE_FONT),
    };
    let seen: String = runs.iter().map(|run| run.text.as_str()).collect();
    let cut = cut_with_ellipsis(&seen, room, NODE_TABLE_FONT);
    let mut left = cut.chars().count() - 1;
    let mut out = String::new();
    for run in &runs {
        let kept: String = run.text.chars().take(left).collect();
        left -= kept.chars().count();
        // The run that holds the last character kept ends the cell.
        let ellipsis = if left == 0 { "…" } else { "" };
        match run.bold {
            true => out += &format!("{BOLD_OPEN}{kept}{ellipsis}{BOLD_CLOSE}"),
            false => out += &format!("{kept}{ellipsis}"),
        }
        if left == 0 {
            break;
        }
    }
    out
}

/// Widths of the columns of a table in width units: each as wide as its widest cell, by the characters seen.
fn table_column_units(table: &[Vec<String>]) -> Vec<usize> {
    let count = table.iter().map(Vec::len).max().unwrap_or(0);
    (0..count)
        .map(|column| {
            table
                .iter()
                .filter_map(|row| row.get(column))
                .map(|cell| text_width_units(&cell_text(cell)))
                .max()
                .unwrap_or(0)
        })
        .collect()
}

fn table_columns_width(units: &[usize]) -> f64 {
    units.iter().sum::<usize>() as f64 * NODE_TABLE_FONT * WIDTH_PER_UNIT
        + units.len().saturating_sub(1) as f64 * NODE_TABLE_COLUMN_GAP
}

/// Width of the node that holds the whole table.
pub fn table_node_width(table: &[Vec<String>]) -> f64 {
    table_columns_width(&table_column_units(table)) + 2.0 * NODE_TABLE_PADDING
}

/// Height of the top block of a table node: the texts stand in it as in a node this high. Beside a picture it
/// is a whole node; otherwise as low as the lines let it be, and no lower than the icons at its corners.
pub(crate) fn table_top_height(lines: &NodeLines, has_picture: bool, node_height: f64) -> f64 {
    if has_picture {
        return node_height;
    }
    let count = |line: &Option<TextLine>| line.as_ref().map_or(0, |line| line.text.lines().count()) as f64;
    let name_height = lines.name.size
        + (lines.name.text.lines().count() as f64 - 1.0) * (lines.name.size + NODE_NAME_LINE_GAP);
    let description = count(&lines.description);
    if description == 0.0 {
        let technology = if lines.technology.is_some() { 14.0 } else { 0.0 };
        return (NODE_ICON_INSET + 4.0).max(name_height + 17.0) + technology;
    }
    let below = if lines.technology.is_some() { NODE_TECHNOLOGY_ROOM } else { NODE_TABLE_TOP_ROOM };
    10.0 + name_height + 4.0 + description * NODE_DESCRIPTION_LINE_STEP + below
}

/// Columns of one table in a node: the left edge of each, from the left edge of the node, and the room of each
/// in width units — a cell longer than that is cut.
#[derive(Debug, Clone, PartialEq)]
pub struct TableColumns {
    pub edges: Vec<f64>,
    pub units: Vec<usize>,
    /// The edges are those of the diagram, not the table's own.
    pub common: bool,
}

/// Columns this wide spread over the room of a node: the first at the left padding, the widest cell of the last
/// ending at the right padding, the room left over shared equally between the gaps. One column stands left.
fn spread_columns(units: &[usize], room: f64) -> Vec<f64> {
    let gaps = units.len().saturating_sub(1) as f64;
    let spare = (room - table_columns_width(units)).max(0.0);
    let gap = NODE_TABLE_COLUMN_GAP + if gaps > 0.0 { spare / gaps } else { 0.0 };
    let mut left = NODE_TABLE_PADDING;
    units
        .iter()
        .map(|&width| {
            let column = left;
            left += width as f64 * NODE_TABLE_FONT * WIDTH_PER_UNIT + gap;
            column
        })
        .collect()
}

/// Columns of a table on its own: as wide as its cells, spread over the room. A table wider than the room loses
/// characters of its widest column, one at a time.
fn own_columns(table: &[Vec<String>], room: f64) -> TableColumns {
    let mut units = table_column_units(table);
    while table_columns_width(&units) > room {
        let widest = (0..units.len()).max_by_key(|&column| (units[column], column)).unwrap_or(0);
        if units.get(widest).is_none_or(|&width| width <= 2) {
            break;
        }
        units[widest] -= 1;
    }
    TableColumns {
        edges: spread_columns(&units, room),
        units,
        common: false,
    }
}

/// Widths every table of the set fits: per column, the widest cell of the tables that have the column.
fn common_units(needs: &[Vec<usize>], set: &[usize]) -> Vec<usize> {
    let count = set.iter().map(|&table| needs[table].len()).max().unwrap_or(0);
    (0..count)
        .map(|column| set.iter().filter_map(|&table| needs[table].get(column)).copied().max().unwrap_or(0))
        .collect()
}

/// Columns of every table of a diagram, in nodes of one width. The tables share their column edges: a column
/// is as wide as its widest cell among all tables, columns are matched by their number from the left, and the
/// room left over is shared equally between the gaps, so that a table spans its node. A table of fewer columns
/// takes the first edges, and its last column has the room up to the right padding. When the shared widths do
/// not fit the node, tables are set aside one at a time until the rest fit: each time the table without which
/// the shared widths are the narrowest — of equals the wider one, then the earlier one. A table set aside has
/// its own columns.
pub fn tables_columns(tables: &[&[Vec<String>]], node_width: f64) -> Vec<TableColumns> {
    let room = node_width - 2.0 * NODE_TABLE_PADDING;
    let needs: Vec<Vec<usize>> = tables.iter().map(|table| table_column_units(table)).collect();
    let mut set: Vec<usize> = (0..tables.len()).collect();
    while set.len() > 1 && table_columns_width(&common_units(&needs, &set)) > room {
        let without = |position: usize| -> f64 {
            let rest: Vec<usize> = set.iter().copied().filter(|&table| table != set[position]).collect();
            table_columns_width(&common_units(&needs, &rest))
        };
        let own = |position: usize| table_columns_width(&needs[set[position]]);
        let aside = (0..set.len())
            .min_by(|&first, &second| without(first).total_cmp(&without(second)).then(own(second).total_cmp(&own(first))))
            .unwrap_or(0);
        set.remove(aside);
    }
    let shared = common_units(&needs, &set);
    let edges = spread_columns(&shared, room);
    let unit = NODE_TABLE_FONT * WIDTH_PER_UNIT;
    tables
        .iter()
        .enumerate()
        .map(|(index, table)| {
            let count = needs[index].len();
            if set.len() < 2 || !set.contains(&index) || count == 0 {
                return own_columns(table, room);
            }
            let mut units = shared[..count].to_vec();
            // The last column of a table runs to the right padding.
            let reach = ((NODE_TABLE_PADDING + room - edges[count - 1]) / unit + 1e-6).floor() as usize;
            units[count - 1] = units[count - 1].max(reach);
            TableColumns {
                edges: edges[..count].to_vec(),
                units,
                common: true,
            }
        })
        .collect()
}

/// Rows of a table padded to the longest one, their cells cut to the columns, and whether a cell was cut.
pub fn table_rows(table: &[Vec<String>], columns: &TableColumns) -> (Vec<Vec<String>>, bool) {
    let mut cut = false;
    let rows = table
        .iter()
        .map(|row| {
            columns
                .units
                .iter()
                .enumerate()
                .map(|(column, &width)| {
                    let cell = row.get(column).map_or("", String::as_str);
                    if text_width_units(&cell_text(cell)) <= width {
                        return cell.to_string();
                    }
                    cut = true;
                    cut_cell(cell, width)
                })
                .collect()
        })
        .collect();
    (rows, cut)
}

/// Table of a node in a node this wide, under the lines of its text, with the columns of the table on its own:
/// the columns of a diagram come from `tables_columns`. A table wider than the node has its cells cut.
pub fn table_layout(
    table: &[Vec<String>],
    lines: &NodeLines,
    has_picture: bool,
    node_width: f64,
    node_height: f64,
) -> TableLayout {
    let columns = own_columns(table, node_width - 2.0 * NODE_TABLE_PADDING);
    let (rows, cut) = table_rows(table, &columns);
    let top_height = table_top_height(lines, has_picture, node_height);
    TableLayout {
        top_height,
        columns: columns.edges,
        rows,
        cut,
    }
}

/// Whether the technology line fits the width at the smallest font.
pub fn technology_fits(node: &NodeText, node_width: f64) -> bool {
    node.technology
        .filter(|text| !text.is_empty())
        .is_none_or(|text| {
            text_width(&format!("[{text}]"), NODE_TECHNOLOGY_FONT.minimum)
                <= node_width - NODE_TEXT_PADDING
        })
}

/// Whether a node fits the width as it is: the name as its rule lets it stand — on one line at its preferred
/// font, for `NAME_ON_ONE_LINE` —, the description on the lines the name leaves, the technology at the smallest
/// font. The common node width grows until every node does.
pub fn node_fits_width(node: &NodeText, node_width: f64, fit: NameFit) -> bool {
    node_lines(node, node_width, fit).plain && technology_fits(node, node_width)
}

/// Whether the node description fits NODE_DESCRIPTION_MAX_LINES lines at this width.
fn description_fits(node: &NodeText, node_width: f64) -> bool {
    node.description.is_none_or(|text| {
        let fonts = NODE_DESCRIPTION_FONT;
        wrap_description(text, description_width(node_width), NODE_DESCRIPTION_MAX_LINES, fonts.preferred)
            .is_some()
    })
}

/// Leading step number of a label line: one or two digits and a dot, followed by a space or nothing.
pub fn step_number(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = line[digits..].strip_prefix('.')?;
    ((1..=2).contains(&digits) && (rest.is_empty() || rest.starts_with(' '))).then(|| &line[..=digits])
}

/// First line with a badge split into the digits of the step number and the rest after it. The dot is not drawn.
pub fn split_step(line: &str) -> Option<(&str, &str)> {
    let number = step_number(line)?;
    Some((number.trim_end_matches('.'), line[number.len()..].trim_start()))
}

/// Width of a first line with a badge, in pixels: the plate, a gap and the rest of the line.
pub fn step_line_width(digits: &str, rest: &str, font_size: f64) -> f64 {
    step_plate_width(digits)
        + if rest.is_empty() { 0.0 } else { STEP_BADGE_TEXT_GAP + text_width(rest, font_size) }
}

/// Relation label plate width in pixels, at the font `font`: 4.8 a character at `EDGE_LABEL_FONT`.
pub fn edge_label_width(text: &str, font: f64) -> f64 {
    30f64.max(text_width_units(text) as f64 * (4.8 * (font / EDGE_LABEL_FONT)) + 2.0 * EDGE_LABEL_SIDE_PAD)
}

/// The room of a relation label's plate on each side of its text, pixels.
pub const EDGE_LABEL_SIDE_PAD: f64 = 5.0;

/// How far the letters of a line reach above its baseline and below it, in ems: the ascenders and the descenders of the
/// font.
pub const INK_ASCENT: f64 = 0.77;
pub const INK_DESCENT: f64 = 0.23;

/// The box of the letters of a relation label drawn in the box `area`, pixels: inside its side padding, from the
/// ascenders of its first line to the descenders of its last. What a head keeps clear of: the padding of the box is
/// room the letters leave.
pub fn edge_label_letters(area: [f64; 4]) -> [f64; 4] {
    [
        area[0] + EDGE_LABEL_SIDE_PAD,
        area[1] + EDGE_LABEL_BASELINE - INK_ASCENT * EDGE_LABEL_FONT,
        area[2] - EDGE_LABEL_SIDE_PAD,
        area[3] - (EDGE_LABEL_HEIGHT - EDGE_LABEL_BASELINE) + INK_DESCENT * EDGE_LABEL_FONT,
    ]
}

/// The height of the text of a relation label whose plate is `height` high, pixels: its lines, without the room of
/// the plate above and below them.
pub fn edge_label_text_height(height: f64) -> f64 {
    height - (EDGE_LABEL_HEIGHT - EDGE_LABEL_LINE_STEP)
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

/// The technology a relation technology line names: `edge_technology_line` undone, for a label that keeps its line.
pub fn edge_technology_name(line: &str) -> &str {
    line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).unwrap_or(line)
}

/// The widest variant of a label that fits the room, or the narrowest one when none does: words are not cut.
pub(crate) fn label_for(shapes: &[EdgeLabelShape], room: f64) -> Option<&EdgeLabelShape> {
    shapes.iter().find(|shape| shape.width <= room).or(shapes.last())
}

/// Relation label variants: text on one, two and more lines, `max_lines` at most, wrapped by words. Lines are balanced:
/// the wrap is chosen to make the longest line shortest. A variant with more lines stays
/// only if it is narrower than the previous one. Technology is always the bottom line. Words are not cut.
/// With `step_badges`, the first line of a label starting with a step number is as wide as its plate and the rest.
/// `font` — the size of the text of the label: `EDGE_LABEL_FONT`, but for a diagram that sets its own. The lines
/// keep their step.
pub fn edge_label_shapes(
    text: Option<&str>,
    technology: Option<&str>,
    step_badges: bool,
    font: f64,
    max_lines: usize,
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
            .map(|(digits, rest)| 30f64.max(step_line_width(digits, rest, font) + 10.0));
        let width = lines
            .iter()
            .enumerate()
            .map(|(index, line)| match (index, badge) {
                (0, Some(width)) => width,
                _ => edge_label_width(line, font),
            })
            .fold(30f64.max(technology_width), f64::max);
        let height = EDGE_LABEL_HEIGHT - EDGE_LABEL_LINE_STEP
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
    for count in 1..=max_lines.min(words.len()) {
        let candidate = shape(balanced_lines(&words, count));
        if shapes
            .last()
            .is_none_or(|previous| candidate.width < previous.width - WIDTH_NOISE)
        {
            shapes.push(candidate);
        }
    }
    shapes
}

/// Words in count consecutive lines with the shortest longest line. Few words, exhaustive search; more than
/// three lines are found line by line.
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
        4.. => {
            // widest[lines][end]: the longest line of the best wrap of the first `end` words onto `lines` lines,
            // and where its last line starts.
            let mut widest = vec![vec![(usize::MAX, 0); n + 1]; count + 1];
            widest[0][0] = (0, 0);
            for lines in 1..=count {
                for end in lines..=n {
                    for start in lines - 1..end {
                        let longest = widest[lines - 1][start].0.max(units(start, end));
                        if widest[lines - 1][start].0 != usize::MAX && longest < widest[lines][end].0 {
                            widest[lines][end] = (longest, start);
                        }
                    }
                }
            }
            let mut breaks = Vec::with_capacity(count - 1);
            let mut end = n;
            for lines in (2..=count).rev() {
                end = widest[lines][end].1;
                breaks.push(end);
            }
            breaks.reverse();
            consider(breaks);
        }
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

/// Frame title plate width in pixels. With `step_badge`, a title starting with a step number measures as its
/// number plate, a gap and the rest of the title, as the first line of a relation label does.
pub fn frame_title_width(text: &str, step_badge: bool) -> f64 {
    let line = match step_badge.then(|| split_step(text)).flatten() {
        Some((digits, rest)) => step_line_width(digits, rest, FRAME_TITLE_FONT),
        None => text_width(text, FRAME_TITLE_FONT),
    };
    30f64.max(line + 10.0)
}

/// Width of a legend item of a mark this wide and a label after it: the mark, the gap, the label, rounded up to a
/// pixel. A label left empty takes no gap.
pub fn legend_mark_item_width(mark: f64, text: &str) -> f64 {
    match text.is_empty() {
        true => mark.ceil(),
        false => (mark + LEGEND_SWATCH_GAP + text_width_units(text) as f64 * LEGEND_ITEM_FONT * LEGEND_ADVANCE_PER_UNIT).ceil(),
    }
}

/// The room between a figure and its name, and between its name and the side of its box, pixels.
pub const FIGURE_TEXT_GAP: f64 = 6.0;
/// The lines a figure's name may take.
const FIGURE_NAME_LINES: usize = 2;

/// The lines of the name of a figure, `beside` pixels between the figure's right and the side of its node: shrunk,
/// wrapped on two lines and cut by the rule of names, in the room less a gap on each side.
pub fn figure_lines(name: &str, beside: f64) -> NodeLines {
    let named = NodeText { name, description: None, technology: None, has_icon: false, has_picture: false };
    // The rule of names measures a name in a node less the insets of its icons: the room is given as such a node.
    let room = beside - 2.0 * FIGURE_TEXT_GAP + 2.0 * NODE_ICON_INSET;
    node_lines(&named, room, NameFit { lines: FIGURE_NAME_LINES, smallest_font: NODE_NAME_FONT.minimum })
}

/// Number for markup: rounded to hundredths, without trailing zeros.
pub(crate) fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, bold: bool) -> CellRun {
        CellRun {
            text: text.to_string(),
            bold,
        }
    }

    #[test]
    fn splits_a_cell_into_plain_and_bold_runs() {
        assert_eq!(cell_runs("id").unwrap(), [run("id", false)]);
        assert_eq!(cell_runs("<b>id</b>").unwrap(), [run("id", true)]);
        assert_eq!(cell_runs("<b>id</b> uuid").unwrap(), [run("id", true), run(" uuid", false)]);
        assert_eq!(
            cell_runs("a <b>b</b> c <b>d</b>").unwrap(),
            [run("a ", false), run("b", true), run(" c ", false), run("d", true)]
        );
        assert_eq!(cell_runs("<b></b>").unwrap(), []);
        // Any other tag, and a lone angle bracket, is text.
        assert_eq!(cell_runs("<i>x</i> a < b").unwrap(), [run("<i>x</i> a < b", false)]);
        assert_eq!(cell_runs("<B>x</B>").unwrap(), [run("<B>x</B>", false)]);
    }

    #[test]
    fn rejects_bold_tags_without_a_pair() {
        assert!(cell_runs("<b>id").unwrap_err().contains("a <b> without a </b> after it"));
        assert!(cell_runs("id</b>").unwrap_err().contains("a </b> without a <b> before it"));
        assert!(cell_runs("</b>id<b>").unwrap_err().contains("a </b> without a <b> before it"));
        assert!(cell_runs("<b>a<b>b</b></b>").unwrap_err().contains("a <b> inside a <b>"));
        assert!(cell_runs("<b>id").unwrap_err().contains("\"<b>id\""));
    }

    #[test]
    fn a_bold_tag_takes_no_width() {
        assert_eq!(cell_text("<b>id</b> uuid"), "id uuid");
        assert_eq!(cell_text("a < b"), "a < b");
        let plain = vec![vec!["booking_id".to_string(), "uuid".to_string()]];
        let bold = vec![vec!["<b>booking_id</b>".to_string(), "<b>uu</b>id".to_string()]];
        assert_eq!(table_column_units(&bold), [10, 4]);
        assert_eq!(table_node_width(&bold), table_node_width(&plain));
    }

    #[test]
    fn a_cut_cell_keeps_its_bold_runs_whole() {
        // Room for six characters: five and the ellipsis.
        assert_eq!(cut_cell("abcdefghij", 6), "abcde…");
        assert_eq!(cut_cell("<b>abcdefghij</b>", 6), "<b>abcde…</b>");
        assert_eq!(cut_cell("<b>abc</b>defghij", 6), "<b>abc</b>de…");
        assert_eq!(cut_cell("ab<b>cdefghij</b>", 6), "ab<b>cde…</b>");
        assert_eq!(cut_cell("abcde<b>fghij</b>", 6), "abcde…");
        assert_eq!(cut_cell("<b>ab</b>cd<b>ef</b>ghij", 6), "<b>ab</b>cd<b>e…</b>");
        for cell in ["<b>abcdefghij</b>", "<b>abc</b>defghij", "<b>ab</b>cd<b>ef</b>ghij", "<b>a_b_c_d_e_f</b>"] {
            for units in 1..10 {
                let cut = cut_cell(cell, units);
                assert!(cell_runs(&cut).is_ok(), "{cut}");
                assert!(text_width_units(&cell_text(&cut)) <= units.max(1), "{cut} in {units}");
            }
        }
    }

    fn table(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect()
    }

    fn columns_of(tables: &[Vec<Vec<String>>], node_width: f64) -> Vec<TableColumns> {
        let tables: Vec<&[Vec<String>]> = tables.iter().map(Vec::as_slice).collect();
        tables_columns(&tables, node_width)
    }

    /// Right end of the widest cell of the last column.
    fn right_end(columns: &TableColumns, last_units: usize) -> f64 {
        columns.edges.last().unwrap() + last_units as f64 * NODE_TABLE_FONT * WIDTH_PER_UNIT
    }

    #[test]
    fn tables_of_a_diagram_share_their_column_edges_and_span_the_node() {
        let tables = [
            table(&[&["<b>id</b>", "uuid", "PK"], &["name", "text"]]),
            table(&[&["id", "uuid", "PK"], &["home_port_id", "timestamp", "FK"]]),
            table(&[&["booking_id", "numeric(12,2)"]]),
            table(&[&["fragile"], &["hazard"]]),
        ];
        let columns = columns_of(&tables, 264.0);
        assert!(columns.iter().all(|table| table.common));
        // One edge per column number, whatever the texts of the table; bold tags take no room.
        assert_eq!(columns[0].edges, columns[1].edges);
        assert_eq!(columns[2].edges, columns[0].edges[..2]);
        assert_eq!(columns[3].edges, [NODE_TABLE_PADDING]);
        // The table spans the node: from the left padding to the right one.
        assert_eq!(columns[0].edges[0], NODE_TABLE_PADDING);
        assert!((right_end(&columns[0], 2) - (264.0 - NODE_TABLE_PADDING)).abs() < 1e-9);
        // The gaps are equal: the room left over is shared between them.
        let gap = |from: usize, units: usize| {
            columns[0].edges[from + 1] - columns[0].edges[from] - units as f64 * NODE_TABLE_FONT * WIDTH_PER_UNIT
        };
        assert!((gap(0, 12) - gap(1, 13)).abs() < 1e-9 && gap(0, 12) > NODE_TABLE_COLUMN_GAP);
        // The last column of a shorter table has the room up to the right padding, and no cell is cut.
        assert!(columns[2].units[1] > 13 && columns[3].units[0] > 40);
        for (table, columns) in tables.iter().zip(&columns) {
            let (rows, cut) = table_rows(table, columns);
            assert!(!cut);
            assert_eq!(rows.iter().map(Vec::len).max(), Some(columns.edges.len()));
        }
    }

    #[test]
    fn one_table_and_one_column_stand_on_their_own() {
        let alone = columns_of(&[table(&[&["id", "uuid", "PK"]])], 264.0);
        assert!(!alone[0].common);
        assert_eq!(alone[0].edges[0], NODE_TABLE_PADDING);
        assert!((right_end(&alone[0], 2) - 254.0).abs() < 1e-9);
        assert_eq!(columns_of(&[table(&[&["fragile"]])], 264.0)[0].edges, [NODE_TABLE_PADDING]);
        assert!(columns_of(&[], 264.0).is_empty());
    }

    #[test]
    fn a_table_with_much_longer_texts_keeps_its_own_columns() {
        let long = "the_previous_state_of_the_changed_booking_row";
        let tables = [
            table(&[&["id", "uuid", "PK"], &["licence", "character varying(64)", "UQ"]]),
            table(&[&[long, "jsonb"], &["at", "timestamp"]]),
            table(&[&["id", "uuid", "PK"], &["hold_tonnes", "integer"]]),
        ];
        let columns = columns_of(&tables, 360.0);
        // Together the widest name and the widest type do not fit; without the long name the rest do.
        assert_eq!(columns.iter().map(|table| table.common).collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(columns[0].edges, columns[2].edges);
        assert_ne!(columns[1].edges[1], columns[0].edges[1]);
        // The table set aside is whole and spans the node too.
        assert_eq!(columns[1].units, [45, 9]);
        assert!((right_end(&columns[1], 9) - 350.0).abs() < 1e-9);
        assert!(!table_rows(&tables[1], &columns[1]).1);
        // Only a table wider than the node on its own is cut.
        let wide = table(&[&[&long.repeat(2), "jsonb"]]);
        let columns = columns_of(&[tables[0].clone(), wide.clone(), tables[2].clone()], 360.0);
        assert!(columns[0].common && !columns[1].common && columns[2].common);
        let (rows, cut) = table_rows(&wide, &columns[1]);
        assert!(cut && rows[0][0].ends_with('…'));
        assert_eq!(table_rows(&tables[0], &columns[0]).1, false);
    }

    #[test]
    fn setting_tables_aside_is_the_same_on_every_run_and_keeps_the_most() {
        // Two tables are equally at fault: either one aside lets the other two share. The wider one of equals
        // goes, then the earlier one.
        let first = table(&[&["a".repeat(40).as_str(), "x"]]);
        let second = table(&[&["b", "y".repeat(40).as_str()]]);
        let third = table(&[&["c", "z"]]);
        let tables = [first.clone(), second.clone(), third.clone()];
        let columns = columns_of(&tables, 360.0);
        assert_eq!(columns.iter().map(|table| table.common).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(columns, columns_of(&tables, 360.0));
        // One table aside is enough: the others stay shared.
        assert_eq!(columns.iter().filter(|table| table.common).count(), 2);
        // The order of the spec decides between equals, not the texts.
        let swapped = columns_of(&[second, first, third], 360.0);
        assert_eq!(swapped.iter().map(|table| table.common).collect::<Vec<_>>(), [false, true, true]);
    }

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
        assert_eq!(edge_label_width("1. calls", EDGE_LABEL_FONT), 8.0 * 4.8 + 10.0);
        assert_eq!(edge_label_width("a", EDGE_LABEL_FONT), 30.0);
    }

    #[test]
    fn edge_label_wraps_into_narrower_lines_with_technology_below() {
        let shapes = edge_label_shapes(Some("reads customer cards in batches"), Some("Kafka"), true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES);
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
        assert_eq!(edge_label_shapes(Some("call"), None, true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES).len(), 1);
        assert_eq!(
            edge_label_shapes(Some("call"), None, true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES)[0].height,
            EDGE_LABEL_HEIGHT
        );
        assert_eq!(edge_label_shapes(None, Some("gRPC"), true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES)[0].lines.len(), 0);
        assert!(edge_label_shapes(None, None, true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES).is_empty());
    }

    #[test]
    fn step_badge_is_a_plate_inside_the_first_line() {
        assert_eq!(step_number("2. request"), Some("2."));
        assert_eq!(step_number("12."), Some("12."));
        assert_eq!(step_number("123. x"), None);
        assert_eq!(step_number("2.5 GB"), None);
        assert_eq!(step_number("v2. x"), None);
        let plain = &edge_label_shapes(Some("2. request"), None, false, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES)[0];
        let badged = &edge_label_shapes(Some("2. request"), None, true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES)[0];
        assert_eq!(split_step("2. request"), Some(("2", "request")));
        assert_eq!(split_step("12."), Some(("12", "")));
        assert_eq!(badged.height, plain.height);
        assert_eq!(step_plate_width("2"), STEP_PLATE_HEIGHT);
        assert_eq!(badged.width, step_plate_width("2") + STEP_BADGE_TEXT_GAP + 7.0 * 4.8 + 10.0);
        assert_eq!(edge_label_shapes(Some("request"), None, true, EDGE_LABEL_FONT, EDGE_LABEL_MAX_LINES)[0].height, EDGE_LABEL_HEIGHT);
    }

    #[test]
    fn a_band_title_with_a_step_number_measures_as_its_plate() {
        let plain = frame_title_width("2. Decode", false);
        assert_eq!(plain, 30f64.max(text_width("2. Decode", FRAME_TITLE_FONT) + 10.0));
        assert_eq!(
            frame_title_width("2. Decode", true),
            step_plate_width("2") + STEP_BADGE_TEXT_GAP + text_width("Decode", FRAME_TITLE_FONT) + 10.0
        );
        assert!(frame_title_width("2. Decode", true) < plain);
        // A title without a number measures as it always did.
        assert_eq!(frame_title_width("Decode", true), frame_title_width("Decode", false));
    }

    #[test]
    fn description_wraps_by_words_into_three_lines_at_most() {
        let width = description_width(264.0);
        let wrap = |text: &str| wrap_description(text, width, NODE_DESCRIPTION_MAX_LINES, 11.0);
        let (lines, size) = wrap("metamodel editor").unwrap();
        assert_eq!(lines, vec!["metamodel editor"]);
        assert_eq!(size, NODE_DESCRIPTION_FONT.preferred);
        let long =
            "accepts metamodel edits, stores package versions and deploys the model to a stand";
        let (lines, _) = wrap(long).unwrap();
        assert!(lines.len() > 1 && lines.len() <= NODE_DESCRIPTION_MAX_LINES);
        assert_eq!(lines.join(" "), long);
        for line in &lines {
            assert!(text_width(line, NODE_DESCRIPTION_FONT.preferred) <= width);
        }
        assert!(wrap(&long.repeat(3)).is_none());
    }

    fn lines_of(name: &str, description: Option<&str>, width: f64) -> NodeLines {
        node_lines(
            &NodeText {
                name,
                description,
                technology: None,
                has_icon: false,
                has_picture: false,
            },
            width,
            NAME_ON_ONE_LINE,
        )
    }

    #[test]
    fn long_name_shrinks_then_takes_two_lines() {
        let short = lines_of("Dock control", Some("moves the freight"), 264.0);
        assert!(short.plain && short.name.size == NODE_NAME_FONT.preferred);
        assert_eq!(short.description.unwrap().size, NODE_DESCRIPTION_FONT.preferred);

        // One line at a smaller font; the description is no larger than the name.
        let smaller = lines_of("Freight ledger of the northern river docks", Some("keeps the books"), 264.0);
        assert_eq!(smaller.name.text.lines().count(), 1);
        assert!(smaller.name.size < NODE_DESCRIPTION_FONT.preferred);
        assert_eq!(smaller.description.unwrap().size, smaller.name.size);

        // Two lines of about the same width, at a larger font than one line would take.
        let wrapped = lines_of("Freight ledger of the northern and the southern river docks", None, 264.0);
        assert_eq!(wrapped.name.text, "Freight ledger of the northern\nand the southern river docks");
        assert!(wrapped.name.size > NODE_NAME_FONT.minimum);
        assert!(!wrapped.plain && !wrapped.name_cut && !wrapped.description_cut);
    }

    #[test]
    fn a_name_beside_a_picture_keeps_no_room_for_a_type_icon() {
        // 15 characters at the preferred font: wider than the room left by the type icon corner, within the room
        // beside a picture.
        let name = "Freight gateway";
        let room = 136.0;
        let width = text_width(name, NODE_NAME_FONT.preferred);
        assert!(width > room - 2.0 * NODE_ICON_INSET && width <= room - NODE_TEXT_PADDING);
        let text = |has_picture| NodeText { name, description: None, technology: None, has_icon: false, has_picture };
        assert!(!node_lines(&text(false), room, NAME_ON_ONE_LINE).plain);
        let beside = node_lines(&text(true), room, NAME_ON_ONE_LINE);
        assert!(beside.plain && beside.name.size == NODE_NAME_FONT.preferred);
    }

    #[test]
    fn what_does_not_fit_is_cut_with_an_ellipsis() {
        let name = "Freight ledger of the northern and the southern river docks";
        let long = "accepts metamodel edits, stores package versions and deploys the model to a stand";
        // A name of two lines leaves two lines to the description.
        let cut = lines_of(name, Some(&long.repeat(2)), 264.0);
        let description = cut.description.unwrap();
        assert!(cut.description_cut && !cut.name_cut);
        assert_eq!(description.text.lines().count(), 2);
        assert!(description.text.ends_with('…'));
        for line in description.text.lines() {
            assert!(text_width(line, description.size) <= description_width(264.0));
        }

        let endless = lines_of(&name.repeat(3), None, 264.0);
        assert!(endless.name_cut);
        assert_eq!(endless.name.text.lines().count(), 2);
        assert!(endless.name.text.ends_with('…'));

        let one_word = lines_of(&"a".repeat(200), None, 264.0);
        assert!(one_word.name_cut && one_word.name.text.ends_with('…'));
        for line in one_word.name.text.lines() {
            assert!(text_width(line, one_word.name.size) <= 264.0 - 2.0 * NODE_ICON_INSET);
        }
    }
}
