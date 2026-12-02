//! The style sheet of a picture, and what it is made of. The sheets of `assets/` — of every picture, of a Gantt chart,
//! of the table of a grid —; the rules written for the picture alone — the colours and classes of its node types and
//! their lines, its tags, the fills of its children, a lit face, the tones of a volume, its bands, the focus of its
//! legend —; the light value put before every variable for a static renderer, which ignores `var()`; the sheet and the
//! scripts compacted for embedding. A colour a rule needs is worked out from the colours of the styles: read as
//! numbers, mixed with white, laid over the mask, moved in OKLCH and written back as a hex value. The embedded font
//! comes in one of two ways (`render.font_optimization`). False: `assets/fonts.css` holds one `@font-face` per subset
//! of JetBrains Mono, and a picture gets the subsets its text needs. True: `assets/jetbrains-mono.ttf` is cut to
//! exactly the characters the picture draws and encoded as WOFF2. Either way the picture carries a short licence
//! notice instead of the notes of the source.

use crate::picture::GeometryFile;
use crate::hashing::HashMap;
use crate::looks::NodeTypes;
use crate::settings::{NodeTypeStyle, RenderSettings};
use crate::text::number;
use read_fonts::collections::IntSet;
use read_fonts::types::{GlyphId, NameId, Tag};
use std::collections::BTreeMap;
use std::fmt::Write;

/// The style sheet of every picture.
pub(crate) const STYLE_CSS: &str = include_str!("../../assets/style.css");
/// The styles of a Gantt chart, written only into its picture.
pub(crate) const GANTT_CSS: &str = include_str!("../../assets/gantt.css");
/// The styles of the table of a grid, written only into a picture that has one.
pub(crate) const GRID_CSS: &str = include_str!("../../assets/grid.css");
/// The styles of the hints: the block under the pointer and the underline of a hinted label; only in a picture
/// with a hint.
pub(crate) const HINT_CSS: &str = include_str!("../../assets/hint.css");
/// The rule of the class of the colour of the primary text for a line, written into the pictures that use it.
pub(crate) const INK_CSS: &str = "svg .q-ink { color: var(--text); }\n";

/// The legend of an architecture or a sequence answers the pointer: a hand on its items; while a type is pointed
/// at, its swatch is ringed in the text colour and the other items fade. The ring colour is taken where the theme
/// sets it, outside the plates that set a text colour of their own. A Gantt chart's legend does not answer.
pub(crate) const LEGEND_FOCUS_CSS: &str = "svg { --focus-ring: var(--text); }\nsvg [data-legend] > g { cursor: pointer; }\n\
svg[data-kind-focus] [data-legend] > g:not([data-kind-match]):not([data-tag-match]) { opacity: __FOCUS_OPACITY__; }\n\
svg[data-kind-focus] [data-kind-match] > rect { stroke: var(--focus-ring); stroke-width: __FOCUS_RING__px; }\n";

/// While a tag is pointed at: every plate of it ringed in the text colour outside its edge, nothing moved; the other
/// plates and legend items fade. The caption of a group of plates and looks lights them all: neither fades the other.
const TAG_FOCUS_CSS: &str = "svg[data-tag-focus] [data-tag-id]:not([data-tag-match]), svg[data-tag-focus] [data-legend] > [data-legend-semantic-kind]:not([data-kind-match]) { opacity: __FOCUS_OPACITY__; }\n\
svg[data-tag-focus] [data-tag-match] rect[class^=\"tag-\"] { stroke: var(--focus-ring); stroke-width: __FOCUS_STROKE__px; paint-order: stroke; }\n";

/// A focus style with the ring and the fade of the model.
pub(crate) fn focus_css(css: &str, settings: &RenderSettings) -> String {
    css.replace("__FOCUS_OPACITY__", &number(1.0 - settings.focus_fade))
        .replace("__FOCUS_RING__", &number(settings.focus_ring_pixels))
        // Under the plate, only the half of the stroke outside its edge shows.
        .replace("__FOCUS_STROKE__", &number(2.0 * settings.focus_ring_pixels))
}

/// The rules of the bands, written only into a picture with a band. A band is two passes — the outline, then the
/// fill — with round joins; its shadow is that of a node: in the light theme only, hidden while the band glows.
pub(crate) const BAND_CSS: &str = "svg .band path { stroke-linejoin: round; }\nsvg .band polygon, svg .band-shadow polygon { stroke-linejoin: round; }\n\
svg .band .bu { stroke: var(--bg); fill: none; }\nsvg .band .buh { fill: var(--bg); stroke: none; }\n\
.band-shadow { pointer-events: none; }\n.band-shadow path { fill: none; stroke: #000; }\n.band-shadow polygon { fill: #000; stroke: #000; }\n\
svg[data-theme=\"dark\"] .band-shadow { display: none; }\n@media (prefers-color-scheme: dark) {\n  svg:not([data-theme]) .band-shadow { display: none; }\n}\n";

/// Node type styles from settings: colour variables of three themes and `c-`, `t-`, `s-` classes of each type. A type
/// whose relation look the relations of `lines` take has the colour of its lines too, and the classes `l-` of the
/// line, `hf-` of a solid head and `hs-` of a head of strokes. A type of `bands` has the fill of its bands besides,
/// and the classes `bh-` of the outline of a head, `bf-` of the fill of a band and `bhf-` of the fill of its head.
pub(crate) fn node_type_css(types: &NodeTypes, lines: &std::collections::BTreeSet<&str>, bands: &std::collections::BTreeSet<&str>) -> String {
    let line_colours = |kind: &str, style: &NodeTypeStyle| {
        style.relation().filter(|_| lines.contains(kind)).map(|look| crate::looks::line_colours(kind, look))
    };
    let band_fills = |kind: &str, style: &NodeTypeStyle| {
        style.look.band.filter(|_| bands.contains(kind))?;
        Some(crate::looks::band_fills(kind))
    };
    let variables = |dark: bool| -> String {
        types
            .iter()
            .map(|(kind, style)| {
                let colors = if dark { &style.dark } else { &style.light };
                let line = line_colours(kind, style).map(|colours| format!(" --{kind}-line: {};", colours[usize::from(dark)])).unwrap_or_default();
                let band = band_fills(kind, style).map(|fills| format!(" --{kind}-band: {};", fills[usize::from(dark)])).unwrap_or_default();
                format!(
                    "--{kind}-fill: {}; --{kind}-stroke: {};{line}{band}",
                    colors.fill, colors.stroke
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut css = themed(&variables(false), &variables(true));
    for kind in types.keys() {
        let _ = writeln!(
            css,
            ".c-{kind} {{ fill: var(--{kind}-fill); stroke: var(--{kind}-stroke); }}\n.t-{kind} {{ fill: var(--{kind}-stroke); }}\nsvg .s-{kind} {{ color: var(--{kind}-stroke); }}"
        );
    }
    // The author's declarations of a type: once, on every element of the type and its legend item. A group passes
    // no stroke to a shape that sets its own: the stroke declarations go to the outline — the border, the line.
    for (kind, style) in types.iter().filter(|(_, style)| !style.css.is_empty()) {
        let (strokes, rest): (Vec<&str>, Vec<&str>) = declarations(&style.css).into_iter().partition(|declaration| is_stroke(declaration));
        if !rest.is_empty() {
            let _ = writeln!(
                css,
                ".css-{kind}, [data-edge-kind=\"{kind}\"], [data-legend-semantic-kind=\"{kind}\"] {{ {} }}",
                rest.join("; ")
            );
        }
        if !strokes.is_empty() {
            let _ = writeln!(css, ".css-{kind}, .outline-{kind}, path[data-edge-kind=\"{kind}\"] {{ {} }}", strokes.join("; "));
        }
    }
    for (kind, style) in types {
        if line_colours(kind, style).is_some() {
            let _ = writeln!(
                css,
                ".l-{kind} {{ stroke: var(--{kind}-line); fill: none; }}\n.hf-{kind} {{ fill: var(--{kind}-line); stroke: none; }}\n.hs-{kind} {{ fill: none; stroke: var(--{kind}-line); }}"
            );
        }
        if band_fills(kind, style).is_some() {
            let _ = writeln!(
                css,
                ".bh-{kind} {{ fill: var(--{kind}-line); stroke: var(--{kind}-line); }}\n.bf-{kind} {{ stroke: var(--{kind}-band); fill: none; }}\n.bhf-{kind} {{ fill: var(--{kind}-band); stroke: none; }}"
            );
        }
    }
    css
}

/// A rule of variables for each theme: the light one, the dark one chosen, and the dark one of a dark system.
fn themed(light: &str, dark: &str) -> String {
    format!(
        "svg, svg[data-theme=\"light\"] {{ {light} }}\nsvg[data-theme=\"dark\"] {{ {dark} }}\n@media (prefers-color-scheme: dark) {{\n  svg:not([data-theme]) {{ {dark} }}\n}}\n"
    )
}

/// The selectors of the rules of the style sheet that declare the variables of the light and the dark theme.
const LIGHT_THEME_RULE: &str = "svg, svg[data-theme=\"light\"] {";
const DARK_THEME_RULE: &str = "svg[data-theme=\"dark\"] {";

/// The variables of the style sheet of every picture in the light theme, or in the dark one: `--bg`, `--text` and
/// the rest, as declared, a colour with an alpha among them.
pub(crate) fn style_variables(dark: bool) -> HashMap<String, String> {
    theme_variables(STYLE_CSS, if dark { DARK_THEME_RULE } else { LIGHT_THEME_RULE })
}

/// The variables of the style sheet of a Gantt chart in the light theme, or in the dark one: the tints of its bands,
/// the colours of its grid and of the today line.
pub(crate) fn gantt_variables(dark: bool) -> HashMap<String, String> {
    theme_variables(GANTT_CSS, if dark { DARK_THEME_RULE } else { LIGHT_THEME_RULE })
}

/// The value of `property` in the rule a line of a style sheet opens with `selector` — the sheet of every picture,
/// or of a Gantt chart's —, as declared; none when the sheet lacks it.
pub(crate) fn declared(gantt: bool, selector: &str, property: &str) -> Option<String> {
    let css = if gantt { GANTT_CSS } else { STYLE_CSS };
    let opening = format!("{selector} {{");
    let rule = css.lines().find_map(|line| line.strip_prefix(&opening))?;
    let body = &rule[..rule.find('}').unwrap_or(rule.len())];
    body.split(';').filter_map(|declaration| declaration.split_once(':')).find(|(name, _)| name.trim() == property).map(|(_, value)| value.trim().to_string())
}

/// Theme variables: declarations of the rules that open with `selector`.
fn theme_variables(css: &str, selector: &str) -> HashMap<String, String> {
    let mut map = HashMap::default();
    let mut rest = css;
    while let Some(start) = rest.find(selector) {
        let body = &rest[start + selector.len()..];
        let end = body.find('}').unwrap_or(body.len());
        for declaration in body[..end].split(';') {
            if let Some((name, value)) = declaration.split_once(':') {
                let name = name.trim();
                if name.starts_with("--") {
                    map.insert(name.to_string(), value.trim().to_string());
                }
            }
        }
        rest = &body[end..];
    }
    map
}

/// Splits the inside of `var(...)` into the variable name and the optional fallback.
fn split_var(inner: &str) -> (&str, Option<&str>) {
    match inner.split_once(',') {
        Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
        None => (inner.trim(), None),
    }
}

/// Where the parenthesis open before `text` closes: the first `)` not matched by a `(` of `text`.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The light literal of the inside of a `var()`: the light value of its variable, else its fallback — itself a
/// `var()` resolved the same way —; none when the fallback holds a `var()` in anything else.
fn light_literal(inner: &str, light: &HashMap<String, String>) -> Option<String> {
    let (name, fallback) = split_var(inner);
    resolve_light(name, light, 0).or_else(|| {
        let fallback = fallback?;
        match fallback.strip_prefix("var(") {
            Some(nested) => closing(nested).filter(|close| nested[close + 1..].trim().is_empty()).and_then(|close| light_literal(&nested[..close], light)),
            None => (!fallback.contains("var(")).then(|| fallback.to_string()),
        }
    })
}

/// Light value of a variable; values that reference other variables are resolved recursively.
fn resolve_light(name: &str, light: &HashMap<String, String>, depth: usize) -> Option<String> {
    let value = light.get(name)?;
    if depth > 8 {
        return None;
    }
    match value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
        Some(inner) => {
            let (inner_name, fallback) = split_var(inner);
            resolve_light(inner_name, light, depth + 1).or_else(|| fallback.map(str::to_string))
        }
        None => Some(value.clone()),
    }
}

/// Static renderers such as librsvg ignore declarations with `var()`. Puts a literal light value before every
/// `prop: var(--name)` declaration; browsers keep the last valid declaration, so the themes still work.
pub fn with_light_fallbacks(css: &str) -> String {
    let light = theme_variables(css, LIGHT_THEME_RULE);
    let mut out = String::with_capacity(css.len() + 2048);
    let mut rest = css;
    while let Some(at) = rest.find("var(") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 4..];
        let literal = closing(after).and_then(|close| light_literal(&after[..close], &light));
        if let Some(literal) = literal {
            let head = out.trim_end();
            if let Some(head) = head.strip_suffix(':') {
                let head = head.trim_end();
                let name_len = head
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .count();
                let start = head.len() - name_len;
                let starts_declaration = head[..start].trim_end().ends_with(['{', ';', '}'])
                    || head[..start].trim().is_empty();
                if name_len > 0 && !head[start..].starts_with("--") && starts_declaration {
                    let declaration = format!("{}: {literal}; ", &head[start..]);
                    out.insert_str(start, &declaration);
                }
            }
        }
        out.push_str("var(");
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The styles of the tags, only in a picture that has them: for every tag drawn, its fill and its text colour in
/// each theme, the class that fills its plates, and the class of the group of a plate that gives its label and its
/// picture the text colour.
pub(crate) fn tags_css(geometry: &GeometryFile, settings: &RenderSettings) -> String {
    if geometry.tags.is_empty() {
        return String::new();
    }
    let variables = |theme: usize| -> String {
        geometry
            .tags
            .iter()
            .map(|tag| format!("--tag-{index}-fill: {}; --tag-{index}-text: {};", tag.fill[theme], tag.text[theme], index = tag.index))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (light, dark) = (variables(0), variables(1));
    let mut css = themed(&light, &dark);
    for tag in &geometry.tags {
        let index = tag.index;
        let _ = writeln!(
            css,
            ".tag-{index} {{ fill: var(--tag-{index}-fill); }}\n.tag-{index}-text {{ fill: var(--tag-{index}-text); color: var(--tag-{index}-text); --text: var(--tag-{index}-text); }}"
        );
    }
    css.push_str(&focus_css(TAG_FOCUS_CSS, settings));
    css
}

/// The styles of the fills of children, only in a picture that has them: for every pair of a child's type — or
/// none — and its parent's type, its fill in each theme, and the class that paints it.
pub(crate) fn children_css(geometry: &GeometryFile, settings: &RenderSettings) -> String {
    let mut pairs: BTreeMap<&str, (Option<&str>, &str)> = BTreeMap::new();
    for node in &geometry.nodes {
        for child in node.children.iter().flat_map(|children| &children.items) {
            pairs.entry(child.tone.as_str()).or_insert((child.node_type.as_deref(), node.node_type.as_str()));
        }
    }
    if pairs.is_empty() {
        return String::new();
    }
    let themes = [style_variables(false), style_variables(true)];
    let shifts = [settings.child_fill_light_shift, settings.child_fill_dark_shift];
    let fill = |theme: usize, node_type: &str| {
        geometry.node_types.get(node_type).map(|style| if theme == 0 { style.light.fill.clone() } else { style.dark.fill.clone() })
    };
    let variables = |theme: usize| -> String {
        let mask = themes[theme].get("--mask").cloned().unwrap_or_default();
        pairs
            .iter()
            .map(|(tone, (child, parent))| {
                let parent_fill = fill(theme, parent).unwrap_or_else(|| CLEAR_FILL.to_string());
                let child_fill = child.and_then(|child| fill(theme, child));
                let color = child_face(&parent_fill, child_fill.as_deref(), &mask, shifts[theme]).unwrap_or_else(|| mask.clone());
                format!("--ch-{tone}: {color};")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (light, dark) = (variables(0), variables(1));
    let mut css = themed(&light, &dark);
    for tone in pairs.keys() {
        let _ = writeln!(css, ".ch-{tone} {{ fill: var(--ch-{tone}); }}");
    }
    css
}

/// The fill of a type the picture does not define: none.
pub(crate) const CLEAR_FILL: &str = "rgba(0, 0, 0, 0)";

/// The opacity of the white wash at the top of a lit face, of the light and the dark theme.
pub(crate) const LIT_WASH: [f64; 2] = [0.6, 0.1];
/// The opacity of the shade at the foot of a lit face, of the light and the dark theme: the colour of the type in the
/// light theme, `LIT_DARK_TONE` in the dark one.
pub(crate) const LIT_SHADE: [f64; 2] = [0.1, 0.2];
pub(crate) const LIT_DARK_TONE: &str = "#000";

/// The styles of a lit face, only in a picture that has one: the opacities of the wash, the shade and the line of
/// each theme, the colour of the shade — the type in the light theme, black in the dark one — and the `width` of
/// the line.
pub(crate) fn lit_css(width: f64) -> String {
    let light = format!("--lit-wash: {}; --lit-shade: {}; --lit-tone: currentcolor; --lit-line: 0.95;", number(LIT_WASH[0]), number(LIT_SHADE[0]));
    let dark = format!("--lit-wash: {}; --lit-shade: {}; --lit-tone: {LIT_DARK_TONE}; --lit-line: 0.3;", number(LIT_WASH[1]), number(LIT_SHADE[1]));
    themed(&light, &dark)
        + &format!(
            ".lit-wash {{ stop-color: #fff; stop-opacity: var(--lit-wash); }}\n.lit-clear {{ stop-color: #fff; stop-opacity: 0; }}\n.lit-shade {{ stop-color: var(--lit-tone); stop-opacity: var(--lit-shade); }}\n\
         .lit {{ pointer-events: none; }}\n.lit-line {{ fill: none; stroke: #fff; stroke-opacity: var(--lit-line); stroke-width: {}; stroke-linecap: round; pointer-events: none; }}\n",
            number(width)
        )
}

/// The tones of the sides of colour `tone` in the light and the dark theme, from the colours of its type and the
/// mask of the theme. A type the picture does not define is muted: the muted text colour for its stroke, no fill.
/// A colour that cannot be read gives its stroke to every tone.
pub(crate) fn side_tones(tone: &str, types: &NodeTypes, settings: &RenderSettings) -> [Tones; 2] {
    let themes = [style_variables(false), style_variables(true)];
    let variable = |theme: usize, name: &str| themes[theme].get(name).cloned().unwrap_or_default();
    [0, 1].map(|theme| {
        let (fill, stroke) = match types.get(tone) {
            Some(style) => {
                let colors = if theme == 0 { &style.light } else { &style.dark };
                (colors.fill.clone(), colors.stroke.clone())
            }
            None => (CLEAR_FILL.to_string(), variable(theme, "--text-muted")),
        };
        let mask = variable(theme, "--mask");
        let tones = match theme {
            0 => light_tones(&fill, &stroke, &mask, settings.node_side_light, settings.node_stack_light_shade),
            _ => dark_tones(&fill, &stroke, &mask, settings.node_side_dark, settings.node_side_dark_chroma),
        };
        tones.unwrap_or_else(|| std::array::from_fn(|_| stroke.clone()))
    })
}

/// The styles of the volume, only in a picture that has one: for every colour of the nodes with a volume, its tones
/// in each theme — the rim, the right side and the bottom of a tile, the near and the far card of a stack — and the
/// classes that fill the cards; the outline of a tile — the stroke of the type, quieter and thinner in the dark
/// theme — and of a card.
pub(crate) fn volume_css(colors: &BTreeMap<&str, ([bool; 2], [Tones; 2])>) -> String {
    let (tiles, stacks) = (colors.values().any(|(has, _)| has[0]), colors.values().any(|(has, _)| has[1]));
    let variables = |theme: usize, outlines: [&str; 2]| -> String {
        let mut declarations: Vec<String> = Vec::new();
        for (wanted, outline) in [tiles, stacks].iter().zip(outlines) {
            if *wanted {
                declarations.push(outline.to_string());
            }
        }
        for (tone, (has, tones)) in colors {
            let [rim, right, bottom, near, far] = &tones[theme];
            if has[0] {
                declarations.push(format!("--{tone}-rim: {rim}; --{tone}-right: {right}; --{tone}-bottom: {bottom};"));
            }
            if has[1] {
                declarations.push(format!("--{tone}-near: {near}; --{tone}-far: {far};"));
            }
        }
        declarations.join(" ")
    };
    let light = variables(0, ["--v-edge: 1; --v-edge-width: 1.5;", "--v-card: 1;"]);
    let dark = variables(1, ["--v-edge: 0.45; --v-edge-width: 1;", "--v-card: 0.85;"]);
    let mut css = themed(&light, &dark);
    if tiles {
        css.push_str(".v-edge { stroke: currentcolor; stroke-opacity: var(--v-edge); stroke-width: var(--v-edge-width); }\n");
    }
    if stacks {
        css.push_str(".v-card { stroke: currentcolor; stroke-opacity: var(--v-card); stroke-width: 1.5; }\n");
    }
    for (tone, (has, _)) in colors {
        if has[1] {
            let _ = writeln!(css, ".vn-{tone} {{ fill: var(--{tone}-near); }}\n.vf-{tone} {{ fill: var(--{tone}-far); }}");
        }
    }
    css
}

/// Styles and script without `/* … */` comments: notes and provenance stay in the sources, the picture is lighter.
/// The font goes in as is: its comment carries the OFL license.
pub(crate) fn without_block_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Styles for embedding: no indentation, no line ends, no space where a style sheet never needs one — after
/// `{ ; : ,` and around braces. A space inside a selector is a combinator and stays: none of those characters
/// is followed by a meaningful space there. Quoted strings are copied as they are.
pub(crate) fn compact_styles(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut quote = None;
    let mut characters = css.chars().peekable();
    while let Some(character) = characters.next() {
        if let Some(open) = quote {
            out.push(character);
            if character == open {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                out.push(character);
            }
            character if character.is_whitespace() => {
                while characters.peek().is_some_and(|next| next.is_whitespace()) {
                    characters.next();
                }
                let after_mark = out.ends_with(['{', '}', ';', ':', ',']) || out.is_empty();
                let before_brace = matches!(characters.peek(), Some('{' | '}') | None);
                if !after_mark && !before_brace {
                    out.push(' ');
                }
            }
            character => out.push(character),
        }
    }
    out
}

/// The script for embedding: no block comments, no lines that are only a `//` comment, no indentation, no empty
/// lines. Nothing inside a line is touched, so strings and addresses stay whole; the line ends stay too.
pub(crate) fn compact_script(script: &str) -> String {
    without_block_comments(script)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tones of one type in one theme: the rim, the right side and the bottom of a tile, the near and the far card
/// of a stack.
pub type Tones = [String; 5];

/// A colour of the styles as sRGB channels, 0 to 255, and its opacity: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(…)` or
/// `rgba(…)`.
fn parse_colour(color: &str) -> Option<([f64; 3], f64)> {
    let color = color.trim();
    if let Some(digits) = color.strip_prefix('#') {
        let channel = |index: usize, width: usize| u8::from_str_radix(&digits[index * width..(index + 1) * width], 16).ok().map(f64::from);
        return match digits.len() {
            3 => Some(([channel(0, 1)? * 17.0, channel(1, 1)? * 17.0, channel(2, 1)? * 17.0], 1.0)),
            6 => Some(([channel(0, 2)?, channel(1, 2)?, channel(2, 2)?], 1.0)),
            8 => Some(([channel(0, 2)?, channel(1, 2)?, channel(2, 2)?], channel(3, 2)? / 255.0)),
            _ => None,
        };
    }
    let inside = color.strip_prefix("rgba(").or_else(|| color.strip_prefix("rgb("))?.strip_suffix(')')?;
    let values: Vec<f64> = inside.split(',').map(|value| value.trim().parse().ok()).collect::<Option<_>>()?;
    match values.as_slice() {
        [r, g, b] => Some(([*r, *g, *b], 1.0)),
        [r, g, b, alpha] => Some(([*r, *g, *b], *alpha)),
        _ => None,
    }
}

/// `top` at opacity `alpha` over the opaque `under`.
fn over(under: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
    [0, 1, 2].map(|index| under[index] * (1.0 - alpha) + top[index] * alpha)
}

/// A colour of the styles laid over the opaque `under`, as one opaque `#rrggbb`; an opaque colour is written the same
/// way. None when either is not a colour of the styles.
pub fn opaque(color: &str, under: &str) -> Option<String> {
    let (top, alpha) = parse_colour(color)?;
    let (under, _) = parse_colour(under)?;
    Some(hex(over(under, top, alpha)))
}

/// A colour of the styles at a further `opacity` laid over the opaque `under`, as one opaque `#rrggbb`: a wash or a
/// shade of a face. None when either is not a colour of the styles.
pub fn tinted(color: &str, opacity: f64, under: &str) -> Option<String> {
    let (top, alpha) = parse_colour(color)?;
    let (under, _) = parse_colour(under)?;
    Some(hex(over(under, top, alpha * opacity)))
}

fn hex(rgb: [f64; 3]) -> String {
    rgb.iter().fold("#".to_string(), |hex, channel| format!("{hex}{:02x}", channel.round().clamp(0.0, 255.0) as u8))
}

/// sRGB, 0 to 255, → OKLCH: lightness, chroma, hue in radians.
fn to_oklch(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|channel| {
        let channel = channel / 255.0;
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
    let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
    [0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s, a.hypot(b), b.atan2(a)]
}

/// OKLCH → sRGB, 0 to 255: the chroma lowered until the colour fits sRGB.
fn from_oklch([lightness, chroma, hue]: [f64; 3]) -> [f64; 3] {
    let mut chroma = chroma;
    loop {
        let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
        let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        let linear = [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ];
        if linear.iter().all(|channel| (-1e-4..=1.0 + 1e-4).contains(channel)) || chroma < 1e-3 {
            return linear.map(|channel| {
                let channel = channel.clamp(0.0, 1.0);
                255.0 * if channel <= 0.003_130_8 { channel * 12.92 } else { 1.055 * channel.powf(1.0 / 2.4) - 0.055 }
            });
        }
        chroma *= 0.97;
    }
}

/// The tones of the light theme: the sides are the type `stroke` mixed with white, `shares` of the stroke for the
/// rim, the right side and the bottom; a card is the face — the type `fill` over the `mask` — under black at
/// `shades` for the near and the far card. None for a colour that is not read.
pub fn light_tones(fill: &str, stroke: &str, mask: &str, shares: [f64; 3], shades: [f64; 2]) -> Option<Tones> {
    let ((fill, alpha), (stroke, _), (mask, _)) = (parse_colour(fill)?, parse_colour(stroke)?, parse_colour(mask)?);
    let side = |share: f64| hex(over([255.0; 3], stroke, share));
    let face = over(mask, fill, alpha);
    let card = |shade: f64| hex(over(face, [0.0; 3], shade));
    Some([side(shares[0]), side(shares[1]), side(shares[2]), card(shades[0]), card(shades[1])])
}

/// The tones of the dark theme: a side has `lightness` of the lightness of the face — the type `fill` over the
/// `mask` — for the rim, the right side and the bottom, and the hue and `chroma` of the chroma of the type
/// `stroke`; the near card takes the tone of the right side, the far one that of the bottom.
pub fn dark_tones(fill: &str, stroke: &str, mask: &str, lightness: [f64; 3], chroma: f64) -> Option<Tones> {
    let ((fill, alpha), (stroke, _), (mask, _)) = (parse_colour(fill)?, parse_colour(stroke)?, parse_colour(mask)?);
    let face = to_oklch(over(mask, fill, alpha))[0];
    let [_, stroke_chroma, hue] = to_oklch(stroke);
    let side = |share: f64| hex(from_oklch([face * share, stroke_chroma * chroma, hue]));
    let [rim, right, bottom] = lightness.map(side);
    Some([rim, right.clone(), bottom.clone(), right, bottom])
}

/// The fill of a child of a node in one theme: the hue and the chroma of a face — the fill of the child's type over
/// the `mask`, or its parent's `fill` over the `mask` for a child without a type — at the lightness of the parent's
/// face moved by `shift` in OKLCH, positive lighter. A move that would pass white or black goes the other
/// way, so a child always stands `shift` apart from its parent, whatever its type. None for a colour that is not
/// read.
pub fn child_face(parent_fill: &str, child_fill: Option<&str>, mask: &str, shift: f64) -> Option<String> {
    let ((parent, alpha), (mask, _)) = (parse_colour(parent_fill)?, parse_colour(mask)?);
    let face = over(mask, parent, alpha);
    let under = match child_fill {
        Some(fill) => {
            let (child, alpha) = parse_colour(fill)?;
            over(mask, child, alpha)
        }
        None => face,
    };
    let lightness = to_oklch(face)[0];
    let [_, chroma, hue] = to_oklch(under);
    let moved = lightness + shift;
    let lightness = if (0.0..=1.0).contains(&moved) { moved } else { lightness - shift };
    Some(hex(from_oklch([lightness, chroma, hue])))
}

/// The relative luminance of an sRGB colour, 0 to 255 per channel, as WCAG 2 defines it.
fn luminance(rgb: [f64; 3]) -> f64 {
    let [r, g, b] = rgb.map(|channel| {
        let channel = channel / 255.0;
        if channel <= 0.040_45 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The contrast ratio of WCAG 2 between two luminances, 1 to 21.
fn contrast(first: f64, second: f64) -> f64 {
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// The colour of a text on `fill`: `light_text` or `dark_text`, whichever has the higher contrast ratio of WCAG 2 with
/// it. A colour that is not read gives the dark text.
pub fn contrast_text<'a>(fill: &str, light_text: &'a str, dark_text: &'a str) -> &'a str {
    let read = |color: &str| parse_colour(color).map(|(rgb, _)| luminance(rgb));
    match (read(fill), read(light_text), read(dark_text)) {
        (Some(fill), Some(light), Some(dark)) if contrast(fill, light) > contrast(fill, dark) => light_text,
        _ => dark_text,
    }
}

/// The subsets of the embedded font, one `@font-face` each.
const FONTS_CSS: &str = include_str!("../../assets/fonts.css");

/// JetBrains Mono 2.304, the variable `JetBrainsMono[wght].ttf` of the official release (sha256 662a196d…c016), its
/// weight axis limited to 400–800 by `fonttools varLib.instancer wght=400:800` (sha256 4e5367ae…9766): the
/// pictures use no lighter weight, and the deltas toward it would take a quarter of every subset.
const FONT_TTF: &[u8] = include_bytes!("../../assets/jetbrains-mono.ttf");

/// The OpenType features a subset keeps: what a browser applies by default to this font — the contextual
/// alternates of its code ligatures, composition, local forms and marks.
const FONT_FEATURES: [&[u8; 4]; 5] = [b"calt", b"ccmp", b"locl", b"mark", b"mkmk"];

/// The tables a subset drops besides those the subsetter drops by default: the advances of a monospace font do not
/// vary with the weight, and the hinting is dropped with its flag.
const DROPPED_TABLES: [&[u8; 4]; 1] = [b"HVAR"];

/// The name records a subset keeps: copyright, family, style, unique name, full name, version, PostScript name;
/// in US English, the language of every record of the font.
const NAME_IDS: std::ops::RangeInclusive<u16> = 0..=6;
const NAME_LANGUAGE: u16 = 0x409;

/// What every picture says about the font it carries. The full licence text is in `assets/fonts-license.txt`.
const FONT_NOTICE: &str = "/* JetBrains Mono: Copyright 2020 The JetBrains Mono Project Authors \
(https://github.com/JetBrains/JetBrainsMono). Licensed under the SIL Open Font License 1.1: \
https://openfontlicense.org */";

/// One `@font-face` rule and the code points of its `unicode-range`.
struct FontFace<'a> {
    rule: &'a str,
    ranges: Vec<(u32, u32)>,
}

/// The rules of the source file. A rule ends at its first `}`: a data address holds none.
fn faces(css: &str) -> Vec<FontFace<'_>> {
    let mut faces = Vec::new();
    let mut rest = css;
    while let Some(start) = rest.find("@font-face") {
        let Some(end) = rest[start..].find('}') else { break };
        let rule = &rest[start..start + end + 1];
        faces.push(FontFace { rule, ranges: unicode_ranges(rule) });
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

/// The notice and the font of a picture whose markup so far is `svg`, as `render.font_optimization` says. A font the
/// subsetter cannot cut falls back to the blocks.
pub(crate) fn font_styles(svg: &str, settings: &RenderSettings) -> String {
    if settings.font_optimization {
        match woff2_for(FONT_TTF, &drawn_characters(svg), &FONT_FEATURES, settings) {
            Ok(woff2) => {
                return format!(
                    "{FONT_NOTICE}\n@font-face {{ font-family: 'JetBrains Mono'; font-style: normal; font-weight: 400 800; \
font-display: swap; src: url(data:font/woff2;base64,{}) format('woff2'); }}",
                    crate::project::base64_encode(&woff2)
                );
            }
            Err(error) => eprintln!("note: the font is not cut to the glyphs of the picture ({error}); the blocks are embedded"),
        }
    }
    blocks_for(svg)
}

/// The bundled `font` cut to `characters` with the OpenType `features`, every script, no hinting, as WOFF2 of the
/// Brotli quality and the `glyf` transform of the settings; one thread, so the bytes are the same on every run.
fn woff2_for(font: &[u8], characters: &IntSet<u32>, features: &[&[u8; 4]], settings: &RenderSettings) -> Result<Vec<u8>, String> {
    let font = read_fonts::FontRef::new(font).map_err(|error| error.to_string())?;
    let tags = |list: &[&[u8; 4]]| list.iter().map(|tag| Tag::new(tag)).collect::<IntSet<Tag>>();
    let mut drop_tables = tags(&DROPPED_TABLES);
    drop_tables.extend(skera::DEFAULT_DROP_TABLES.iter().copied());
    let mut scripts = IntSet::empty();
    scripts.invert();
    let plan = skera::Plan::new(
        &IntSet::<GlyphId>::empty(),
        characters,
        &font,
        skera::SubsetFlags::SUBSET_FLAGS_NO_HINTING,
        &drop_tables,
        &scripts,
        &tags(features),
        &NAME_IDS.map(NameId::new).collect(),
        &std::iter::once(NAME_LANGUAGE).collect(),
    );
    let ttf = skera::subset_font(&font, &plan).map_err(|error| format!("{error:?}"))?;
    let mut options = ttf2woff2::EncodeOptions::default();
    options.quality = ttf2woff2::BrotliQuality::from(settings.font_brotli_quality);
    options.transform_glyf_loca = true;
    ttf2woff2::encode_with_options(&ttf, options).map_err(|error| error.to_string())
}

/// The characters a picture draws: the text between its tags, its entities decoded, outside scripts, styles and
/// comments; the visible text of its hints, which the hint script shows in the font of the picture; and the space.
fn drawn_characters(svg: &str) -> IntSet<u32> {
    let mut characters: IntSet<u32> = std::iter::once(u32::from(' ')).collect();
    let mut rest = svg;
    while let Some(open) = rest.find('<') {
        add_text(&rest[..open], &mut characters);
        rest = &rest[open..];
        let close = [("<script", "</script>"), ("<style", "</style>"), ("<!--", "-->"), ("<", ">")]
            .iter()
            .find(|(start, _)| rest.starts_with(start))
            .map_or(">", |&(_, close)| close);
        let end = rest.find(close).map_or(rest.len(), |end| end + close.len());
        let mut tag = &rest[..end];
        while let Some(at) = tag.find(HINT_ATTRIBUTE) {
            let value = &tag[at + HINT_ATTRIBUTE.len()..];
            let value = &value[..value.find('"').unwrap_or(value.len())];
            add_text(&crate::hints::text(&decoded(value)), &mut characters);
            tag = &tag[at + HINT_ATTRIBUTE.len() + value.len()..];
        }
        rest = &rest[end..];
    }
    add_text(rest, &mut characters);
    characters
}

/// The attribute that holds a hint, up to its value.
const HINT_ATTRIBUTE: &str = " data-hint=\"";

/// The characters of a text node, `&amp;`, `&#39;` and the like decoded; line breaks and tabs left out.
fn add_text(text: &str, characters: &mut IntSet<u32>) {
    characters.extend(decoded(text).chars().filter(|code| !code.is_control()).map(u32::from));
}

/// A text of the markup with `&amp;`, `&#39;` and the like decoded.
fn decoded(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let entity = rest.strip_prefix('&').and_then(|tail| tail.split_once(';')).and_then(|(name, tail)| {
            let code = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => match name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    Some(hex) => char::from_u32(u32::from_str_radix(hex, 16).ok()?)?,
                    None => char::from_u32(name.strip_prefix('#')?.parse().ok()?)?,
                },
            };
            Some((code, tail))
        });
        let (code, tail) = entity.unwrap_or((character, &rest[character.len_utf8()..]));
        out.push(code);
        rest = tail;
    }
    out
}

/// The notice and the subsets that cover a character of `text`, one rule per line.
fn blocks_for(text: &str) -> String {
    let mut out = String::from(FONT_NOTICE);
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

/// The declarations of CSS, each trimmed, split at the semicolons outside quotes and brackets: a `data:` address
/// keeps its own.
fn declarations(css: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut start) = (0usize, None, 0);
    for (at, character) in css.char_indices() {
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(character),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                parts.push(css[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(css[start..].trim());
    parts.retain(|part| !part.is_empty());
    parts
}

/// A declaration of the stroke of a shape: `stroke`, `stroke-width`, `stroke-dasharray` and the like.
fn is_stroke(declaration: &str) -> bool {
    declaration.split(':').next().is_some_and(|property| property.trim().to_ascii_lowercase().starts_with("stroke"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CSS of a type splits at the semicolons between declarations, never inside an address; the stroke
    /// declarations are told from the rest.
    #[test]
    fn css_splits_into_declarations_and_strokes() {
        let css = r#"opacity: 0.8; background: url("data:image/svg+xml;base64,AA");stroke-width:3;"#;
        assert_eq!(declarations(css), ["opacity: 0.8", r#"background: url("data:image/svg+xml;base64,AA")"#, "stroke-width:3"]);
        assert!(is_stroke(" Stroke-Width: 3") && !is_stroke("filter: none"));
    }

    /// Node types are styled by generated classes `c-<type>`, `t-<type>` and `s-<type>`. A class the styles write
    /// by hand with one of these names would repaint every node of that type.
    #[test]
    fn fixed_classes_do_not_take_node_type_names() {
        let types = crate::project::tests::home().node_types(None).unwrap();
        let css = without_block_comments(STYLE_CSS);
        for part in css.split('.').skip(1) {
            let class: String = part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let kind = ["c-", "t-", "s-"].iter().find_map(|prefix| class.strip_prefix(prefix));
            assert!(
                kind.is_none_or(|kind| !types.contains_key(kind)),
                "class .{class} of the styles is the class of the node type {}",
                kind.unwrap_or_default()
            );
        }
    }

    #[test]
    fn compacts_styles_and_script() {
        assert_eq!(
            compact_styles("svg .a > b,\n  c:hover { fill: red;  font: 'A  B', x; }\n@media (x: y) {\n  d { e: f; }\n}\n"),
            "svg .a > b,c:hover{fill:red;font:'A  B',x;}@media (x:y){d{e:f;}}"
        );
        assert_eq!(
            compact_script("/* a */\n  // b\n  var u = 'http://x'; // c\n\n  f();\n"),
            "var u = 'http://x'; // c\nf();"
        );
    }

    #[test]
    fn strips_block_comments() {
        assert_eq!(
            without_block_comments("/* a */\nb { c: d; } /* e */\n\nf"),
            "b { c: d; } \nf"
        );
    }

    #[test]
    fn puts_light_value_before_variable() {
        let css = "svg, svg[data-theme=\"light\"] { --a: #111; --b: var(--a); --n: 1px; }\nsvg[data-theme=\"dark\"] { --a: #fff; }\n.x { stroke: var(--b); width: 2px; fill:var(--missing); w: var(--m, 3px); }";
        let out = with_light_fallbacks(css);
        assert!(out.contains(".x { stroke: #111; stroke: var(--b); width: 2px; fill:var(--missing);"));
        assert!(out.contains("w: 3px; w: var(--m, 3px);"));
        assert!(out.contains("svg[data-theme=\"dark\"] { --a: #fff; }"));
        // A fallback that is a variable resolves the same way; one that holds a variable in anything else gives none.
        let nested = with_light_fallbacks(".y { color: var(--m, var(--b, red)); fill: var(--m, var(--o, red)); stroke: var(--m, mix(var(--b))); }");
        assert!(nested.contains("color: red; color: var(--m, var(--b, red)); fill: red; fill: var(--m, var(--o, red)); stroke: var(--m, mix(var(--b))); }"), "{nested}");
    }

    #[test]
    fn svg_style_has_literal_before_var() {
        let svg = with_light_fallbacks(&without_block_comments(STYLE_CSS));
        assert!(svg.contains("stroke: #94a3b8; stroke: var(--arrow)"));
    }


    #[test]
    fn reads_the_colours_of_the_styles() {
        assert_eq!(parse_colour("#059669"), Some(([5.0, 150.0, 105.0], 1.0)));
        assert_eq!(parse_colour("#fff"), Some(([255.0; 3], 1.0)));
        assert_eq!(parse_colour("rgba(52, 211, 153, 0.18)"), Some(([52.0, 211.0, 153.0], 0.18)));
        assert_eq!(parse_colour("rgb(1,2,3)"), Some(([1.0, 2.0, 3.0], 1.0)));
        assert_eq!(parse_colour("teal"), None);
        assert_eq!(parse_colour("#12"), None);
    }

    /// A child stands apart from its parent by its fill in both themes: of no type, of its parent's type and of
    /// another type, over a pale face and a dark one.
    #[test]
    fn a_child_differs_from_its_parent_in_lightness() {
        let lightness = |color: &str| to_oklch(parse_colour(color).unwrap().0)[0];
        let themes = [("#ffffff", 0.05), ("#ffffff", -0.05), ("#0f172a", 0.07)];
        let fills = ["rgba(52, 211, 153, 0.18)", "rgba(167, 139, 250, 0.2)", "rgba(6, 78, 59, 0.4)", "rgba(0, 0, 0, 0)"];
        for (mask, shift) in themes {
            for parent in fills {
                let face = lightness(&hex(over(parse_colour(mask).unwrap().0, parse_colour(parent).unwrap().0, parse_colour(parent).unwrap().1)));
                for child in [None, Some(parent), Some(fills[1])] {
                    let tone = child_face(parent, child, mask, shift).unwrap();
                    let apart = (lightness(&tone) - face).abs();
                    assert!(apart >= shift.abs() * 0.9, "{parent} {child:?} over {mask}: {tone} is {apart} apart");
                }
            }
        }
        assert_eq!(child_face("teal", None, "#ffffff", 0.05), None);
    }

    #[test]
    fn a_text_takes_the_colour_of_higher_contrast() {
        assert_eq!(contrast_text("#1e3a8a", "#ffffff", "#0f172a"), "#ffffff");
        assert_eq!(contrast_text("#fde68a", "#ffffff", "#0f172a"), "#0f172a");
        assert_eq!(contrast_text("#000", "#fff", "#0f172a"), "#fff");
        assert_eq!(contrast_text("teal", "#fff", "#0f172a"), "#0f172a");
        assert!((contrast(luminance([255.0; 3]), luminance([0.0; 3])) - 21.0).abs() < 1e-9);
    }

    /// The tones of a service — the samples the look was chosen on: the stroke mixed with white in the light theme,
    /// the face in the hue of the stroke in the dark one, the near and the far card of a stack.
    #[test]
    fn the_tones_of_a_service_are_those_of_the_samples() {
        let light = light_tones("rgba(52, 211, 153, 0.18)", "#059669", "#ffffff", [0.2, 0.36, 0.55], [0.04, 0.08]).unwrap();
        assert_eq!(light, ["#cdeae1", "#a5d9c9", "#75c5ad", "#d2ede3", "#c9e3da"].map(String::from));
        let dark = dark_tones("rgba(6, 78, 59, 0.4)", "#34d399", "#0f172a", [1.0, 0.94, 0.87], 0.8).unwrap();
        assert_eq!(dark, ["#00301f", "#002c1c", "#012618", "#002c1c", "#012618"].map(String::from));
    }


    #[test]
    fn reads_ranges_of_every_face() {
        let faces = faces(FONTS_CSS);
        assert_eq!(faces.len(), 2);
        assert!(faces.iter().all(|face| !face.ranges.is_empty()));
        assert_eq!(unicode_ranges("x { unicode-range: U+0400-045F, U+2116; }"), vec![(0x400, 0x45F), (0x2116, 0x2116)]);
    }

    #[test]
    fn latin_text_takes_one_subset_and_cyrillic_text_two() {
        let latin = blocks_for("Dock control · 42");
        assert_eq!(latin.matches("@font-face").count(), 1);
        assert!(latin.starts_with("/* JetBrains Mono: Copyright"));
        assert_eq!(blocks_for("Док control").matches("@font-face").count(), 2);
    }

    #[test]
    fn a_picture_draws_the_text_between_its_tags() {
        let svg = "<svg><style>.a { b: c }</style><script>if (x < y) z();</script><!-- q -->\n  <text x=\"1\">A&amp;b &#1046;&#x416;</text></svg>";
        let drawn: String = drawn_characters(svg).iter().filter_map(char::from_u32).collect();
        assert_eq!(drawn, " &AbЖ");
        assert_eq!(crate::project::base64_encode(b"Ma"), "TWE=");
        assert_eq!(crate::project::base64_encode(b"Man!"), "TWFuIQ==");
    }

    #[test]
    fn glyphs_carry_one_face_cut_to_the_text() {
        let settings = crate::settings::Settings::load(None).unwrap().render;
        let latin = font_styles("<text>Dock</text>", &settings);
        let both = font_styles("<text>Dock Док</text>", &settings);
        assert_eq!(latin.matches("@font-face").count(), 1);
        assert!(latin.starts_with(FONT_NOTICE) && latin.contains("font/woff2;base64,d09GMg"));
        assert!(latin.len() < both.len() && both.len() < blocks_for("Dock Док").len());
    }
}
