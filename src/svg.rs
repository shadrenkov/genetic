//! Renderer: geometry → SVG with light and dark theme styles, an embedded font, icons and a hover
//! highlighting script. Computes no geometry: rounds polyline corners, escapes text, writes markup.
//! Markup, classes and attributes follow Archify; the source of each function is in docs/archify-map.md.

use crate::files::{
    BarGeometry, EdgeGeometry, FrameGeometry, GanttGeometry, GanttItem, GanttShape, GeometryFile, LabelPlace, LegendGeometry,
    NodeGeometry, PictureGeometry, TableGeometry, TextBoxGeometry, TrunkGeometry,
};
use crate::icons::IconFolder;
use crate::settings::{LabelBackground, NodeTypeStyle, RenderSettings, SequenceSettings, StepColor, TrunkLine};
use crate::random::Random;
use crate::files::HintRule;
use crate::spec::{Activations, Face, LineStyle, SignalWords, Switch, Volume};
use crate::hints::{Rect, overlaps};
use crate::text;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const HOVER_JS: &str = include_str!("../assets/hover.js");
/// The styles and the today script of a Gantt chart, written only into its picture.
const GANTT_CSS: &str = include_str!("../assets/gantt.css");
const TODAY_JS: &str = include_str!("../assets/today.js");
/// The element that carries the text of the spec file, word for word, at the end of the picture.
const SPEC_OPEN: &str = r#"<metadata id="genetic-spec"><![CDATA["#;
const SPEC_CLOSE: &str = "]]></metadata>";
/// The element that carries the layout of a picture of the search, one line of JSON, right after the spec.
const LAYOUT_OPEN: &str = r#"<metadata id="genetic-layout"><![CDATA["#;
const LAYOUT_CLOSE: &str = SPEC_CLOSE;
/// A CDATA section cannot hold its own end: the text is cut there and goes on in the next section.
const CDATA_END: &str = "]]>";
const CDATA_SPLIT: &str = "]]]]><![CDATA[>";

/// Hover of the blocks of steps of a sequence, written only into a picture that has a block. A block holds no
/// node, so the hover script would leave its frame dimmed for ever: this one runs after it and lights the frame
/// and the title of every block one of whose steps is bright, and with the frame the layers that repeat its fill
/// on the plates of labels and titles. The frames and their titles are drawn in one order.
const BLOCK_HOVER_JS: &str = r#"
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;
  function all(selector) { return Array.prototype.slice.call(svg.querySelectorAll(selector)); }
  function light() {
    var bright = {};
    all('[data-edge-id][data-focus-match], [data-edge-id][data-relationship-preview]').forEach(function (el) { bright[el.getAttribute('data-edge-id')] = true; });
    var titles = all('[data-frame-title]');
    all('path[data-frame-id]').forEach(function (frame, index) {
      var steps = frame.getAttribute('data-frame-steps');
      if (!steps || !JSON.parse(steps).some(function (id) { return bright[id] === true; })) return;
      var id = frame.getAttribute('data-frame-id');
      frame.setAttribute('data-frame-bright', '');
      if (titles[index]) titles[index].setAttribute('data-frame-bright', '');
      all('rect[data-frame-id]').forEach(function (layer) { if (layer.getAttribute('data-frame-id') === id) layer.setAttribute('data-frame-bright', ''); });
    });
  }
  svg.addEventListener('pointerover', light);
  svg.addEventListener('focusin', light);
})();
"#;

/// The hover signals of a sequence, written only into the picture of a sequence. The hover script lays a copy
/// of every bright step of the hovered node over the picture, in the order of the steps, each with a dash that
/// runs along it — all at once. This one runs after it and puts the copies on one clock: the dash of a step
/// leaves when the dash of the bright step before arrives, and after the last one the chain starts anew, so one
/// signal is seen at a time. A new hover makes new copies: the chain starts from its first step. A step takes
/// `SLOT` seconds, longer when it is long: its dash rides no faster than `FASTEST` pixels a second. With reduced
/// motion nothing runs and the copies stand as the styles draw them.
const STEP_CHAIN_JS: &str = r#"
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;
  if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  var SLOT = __SLOT__;
  var FASTEST = __FASTEST__;
  var DASH = 0.075;
  function chain() {
    var layer = svg.querySelector('.semantic-lens-overlay:not([data-step-chain])');
    if (!layer) return;
    layer.setAttribute('data-step-chain', '');
    var flows = Array.prototype.slice.call(layer.querySelectorAll('.semantic-lens-flow'));
    if (!flows.length || !flows[0].animate) return;
    var slots = flows.map(function (flow) { return Math.max(SLOT, flow.getTotalLength() / FASTEST); });
    var total = slots.reduce(function (sum, slot) { return sum + slot; }, 0);
    var clock = document.timeline ? document.timeline.currentTime : null;
    var start = 0;
    flows.forEach(function (flow, index) {
      var from = start / total;
      start += slots[index];
      var to = index + 1 === flows.length ? 1 : start / total;
      flow.style.animation = 'none';
      flow.style.opacity = '0';
      var frames = [];
      if (from > 0) frames.push({ offset: 0, opacity: 0, strokeDashoffset: 0 }, { offset: from, opacity: 0, strokeDashoffset: 0 });
      frames.push({ offset: from, opacity: 0.9, strokeDashoffset: 0 }, { offset: to, opacity: 0.9, strokeDashoffset: DASH - 1 });
      if (to < 1) frames.push({ offset: to, opacity: 0, strokeDashoffset: DASH - 1 }, { offset: 1, opacity: 0, strokeDashoffset: DASH - 1 });
      var run = flow.animate(frames, { duration: total * 1000, iterations: Infinity });
      if (clock !== null) run.startTime = clock;
    });
  }
  svg.addEventListener('pointerover', chain);
  svg.addEventListener('focusin', chain);
})();
"#;

/// Line corner radius.
const CORNER_RADIUS: f64 = 8.0;
/// Brand icon: size and inset of the icon inside its plate.
const ICON_SIZE: f64 = 16.0;
const ICON_INSET: f64 = 3.0;
/// Node type icon: size.
const TYPE_MARK_SIZE: f64 = 11.0;
/// Node box: the radius of its smooth corners and the width of its border.
const NODE_CORNER_RADIUS: f64 = 6.0;
const NODE_BORDER_WIDTH: f64 = 1.5;

type NodeTypes = BTreeMap<String, NodeTypeStyle>;

/// Icon of a node with an undefined type.
const NEUTRAL_MARK_SHAPE: &str = r#"<rect x="3" y="3" width="10" height="10" rx="2"/><circle cx="8" cy="8" r="1.2" class="sigil-fill"/>"#;

/// Node type classes: fill and stroke `c-`, text `t-`, icon `s-`. An undefined type is muted.
fn fill_class(node_type: &str, types: &NodeTypes) -> String {
    if types.contains_key(node_type) {
        format!("c-{node_type}")
    } else {
        "c-mask".to_string()
    }
}

fn accent_class(node_type: &str, types: &NodeTypes) -> String {
    if types.contains_key(node_type) {
        format!("t-{node_type}")
    } else {
        "t-muted".to_string()
    }
}

/// Node type styles from settings: colour variables of three themes and `c-`, `t-`, `s-` classes of each type.
fn node_type_css(types: &NodeTypes) -> String {
    let variables = |dark: bool| -> String {
        types
            .iter()
            .map(|(kind, style)| {
                let colors = if dark { &style.dark } else { &style.light };
                format!(
                    "--{kind}-fill: {}; --{kind}-stroke: {};",
                    colors.fill, colors.stroke
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut css = format!(
        "svg, svg[data-theme=\"light\"] {{ {} }}\nsvg[data-theme=\"dark\"] {{ {} }}\n@media (prefers-color-scheme: dark) {{\n  svg:not([data-theme]) {{ {} }}\n}}\n",
        variables(false),
        variables(true),
        variables(true)
    );
    for kind in types.keys() {
        let _ = writeln!(
            css,
            ".c-{kind} {{ fill: var(--{kind}-fill); stroke: var(--{kind}-stroke); }}\n.t-{kind} {{ fill: var(--{kind}-stroke); }}\nsvg .s-{kind} {{ color: var(--{kind}-stroke); }}"
        );
    }
    css
}

/// Light theme variables: declarations of the rules whose selector is `svg, svg[data-theme="light"]`.
fn light_variables(css: &str) -> HashMap<String, String> {
    theme_variables(css, "svg, svg[data-theme=\"light\"] {")
}

/// Theme variables: declarations of the rules that open with `selector`.
fn theme_variables(css: &str, selector: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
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
    let light = light_variables(css);
    let mut out = String::with_capacity(css.len() + 2048);
    let mut rest = css;
    while let Some(at) = rest.find("var(") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 4..];
        let literal = after.find(')').and_then(|close| {
            let (name, fallback) = split_var(&after[..close]);
            resolve_light(name, &light, 0).or_else(|| fallback.map(str::to_string))
        });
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

/// Line class and arrowhead marker by relation variant.
fn arrow_classes(variant: &str) -> (&'static str, &'static str, &'static str) {
    match variant {
        "emphasis" => ("a-emphasis", "arrowhead-emphasis", "t-emphasis"),
        "security" => ("a-security", "arrowhead-security", "t-security-line"),
        _ => ("a-default", "arrowhead", "t-muted"),
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(character),
        }
    }
    out
}

/// Number for markup: rounded to hundredths, without trailing zeros.
fn number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}

/// Number for a scale: four decimal places.
fn number4(value: f64) -> String {
    format!("{}", (value * 10000.0).round() / 10000.0)
}

/// Smooth corner: the curve starts SMOOTH_EXTENT radii from the vertex and its handles reach SMOOTH_HANDLE of that
/// distance from the vertex — the straight side flows into the turn without a jump in curvature.
const SMOOTH_EXTENT: f64 = 1.6;
const SMOOTH_HANDLE: f64 = 0.2;

/// Polyline with smooth rounded corners up to CORNER_RADIUS.
pub fn rounded_path(points: &[[f64; 2]]) -> String {
    let mut path = format!("M {} {}", number(points[0][0]), number(points[0][1]));
    for index in 1..points.len().saturating_sub(1) {
        let ([px, py], [cx, cy], [nx, ny]) = (points[index - 1], points[index], points[index + 1]);
        let incoming = (cx - px).hypot(cy - py);
        let outgoing = (nx - cx).hypot(ny - cy);
        let extent = (CORNER_RADIUS * SMOOTH_EXTENT).min(incoming / 2.0).min(outgoing / 2.0);
        if extent < 1.0 {
            let _ = write!(path, " L {} {}", number(cx), number(cy));
            continue;
        }
        let along_in = |distance: f64| (cx - (cx - px) / incoming * distance, cy - (cy - py) / incoming * distance);
        let along_out = |distance: f64| (cx + (nx - cx) / outgoing * distance, cy + (ny - cy) / outgoing * distance);
        let (before, first) = (along_in(extent), along_in(extent * SMOOTH_HANDLE));
        let (second, after) = (along_out(extent * SMOOTH_HANDLE), along_out(extent));
        let _ = write!(
            path,
            " L {} {} C {} {} {} {} {} {}",
            number(before.0),
            number(before.1),
            number(first.0),
            number(first.1),
            number(second.0),
            number(second.1),
            number(after.0),
            number(after.1)
        );
    }
    let last = points[points.len() - 1];
    let _ = write!(path, " L {} {}", number(last[0]), number(last[1]));
    path
}

/// Rectangle with smooth corners of the given radius, as a path.
fn smooth_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> String {
    let extent = (radius * SMOOTH_EXTENT).min(width / 2.0).min(height / 2.0);
    let handle = extent * SMOOTH_HANDLE;
    let (right, bottom) = (x + width, y + height);
    let n = number;
    format!(
        "M {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} Z",
        n(x + extent), n(y), n(right - extent), n(y),
        n(right - handle), n(y), n(right), n(y + handle), n(right), n(y + extent),
        n(right), n(bottom - extent),
        n(right), n(bottom - handle), n(right - handle), n(bottom), n(right - extent), n(bottom),
        n(x + extent), n(bottom),
        n(x + handle), n(bottom), n(x), n(bottom - handle), n(x), n(bottom - extent),
        n(x), n(y + extent),
        n(x), n(y + handle), n(x + handle), n(y), n(x + extent), n(y),
    )
}

/// The outline of `smooth_rect` written short: relative steps, no space before a minus sign. A lit face draws its
/// outline once more, so every byte of it counts per node.
fn smooth_rect_short(x: f64, y: f64, width: f64, height: f64, radius: f64) -> String {
    let extent = (radius * SMOOTH_EXTENT).min(width / 2.0).min(height / 2.0);
    let handle = extent * SMOOTH_HANDLE;
    let (side, sweep) = (extent - handle, height - 2.0 * extent);
    short_path(&[
        ('M', &[x + extent, y]),
        ('h', &[width - 2.0 * extent]),
        ('c', &[side, 0.0, extent, handle, extent, extent]),
        ('v', &[sweep]),
        ('c', &[0.0, side, -handle, extent, -extent, extent]),
        ('h', &[2.0 * extent - width]),
        ('c', &[-side, 0.0, -extent, -handle, -extent, -extent]),
        ('v', &[-sweep]),
        ('c', &[0.0, -side, handle, -extent, extent, -extent]),
        ('z', &[]),
    ])
}

/// A path written short from its steps, each a command and its numbers: no space before a minus sign.
fn short_path(steps: &[(char, &[f64])]) -> String {
    let mut path = String::new();
    for (command, values) in steps {
        path.push(*command);
        for (index, value) in values.iter().enumerate() {
            let value = number(*value);
            if index > 0 && !value.starts_with('-') {
                path.push(' ');
            }
            path.push_str(&value);
        }
    }
    path
}

fn wrap_in_link(href: Option<&str>, body: String) -> String {
    match href {
        Some(href) => format!(
            r#"<a href="{}" target="_top" class="diagram-link">{body}</a>"#,
            escape(href)
        ),
        None => body,
    }
}

fn edge_attributes(edge: &EdgeGeometry) -> String {
    let label = edge
        .label
        .as_ref()
        .map(|label| {
            let title: Vec<&str> = label
                .text
                .lines()
                .chain(label.technology.as_deref())
                .collect();
            format!(r#" data-edge-label="{}""#, escape(&title.join(" ")))
        })
        .unwrap_or_default();
    format!(
        r#"data-edge-from="{}" data-edge-to="{}" data-edge-id="{}"{label}{}"#,
        escape(&edge.from),
        escape(&edge.to),
        escape(&edge.id),
        has_link(edge.href.as_deref())
    )
}

/// Styles and script without `/* … */` comments: notes and provenance stay in the sources, the picture is lighter.
/// The font goes in as is: its comment carries the OFL license.
fn without_block_comments(text: &str) -> String {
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
fn compact_styles(css: &str) -> String {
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
fn compact_script(script: &str) -> String {
    without_block_comments(script)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Marks an element with a link: styles use it to choose the cursor and highlight strength.
fn has_link(href: Option<&str>) -> &'static str {
    if href.is_some() {
        r#" data-has-link="""#
    } else {
        ""
    }
}

fn render_type_mark(node_type: &str, types: &NodeTypes, x: f64, y: f64) -> String {
    render_type_mark_sized(node_type, types, x, y, TYPE_MARK_SIZE)
}

fn render_type_mark_sized(node_type: &str, types: &NodeTypes, x: f64, y: f64, size: f64) -> String {
    let (shape, tone) = match types.get(node_type) {
        Some(style) => (style.icon_svg.as_str(), node_type),
        None => (NEUTRAL_MARK_SHAPE, "muted"),
    };
    format!(
        r#"<g aria-hidden="true" class="semantic-sigil s-{tone}" transform="translate({} {}) scale({})">{shape}</g>"#,
        number(x),
        number(y),
        number(size / 16.0)
    )
}

fn render_icon(icon: &str, icons: &IconFolder, x: f64, y: f64) -> String {
    let content = match icons.data_uri(icon) {
        Some(data_uri) => format!(
            r#"<image href="{data_uri}" x="{inset}" y="{inset}" width="{size}" height="{size}" preserveAspectRatio="xMidYMid meet"/>"#,
            inset = number(ICON_INSET),
            size = number(ICON_SIZE - 2.0 * ICON_INSET)
        ),
        // No icon file: a placeholder sign.
        None => format!(
            r#"<g transform="scale({})" class="brand-mark-fallback"><circle cx="10" cy="10" r="5.2"/><path d="M4.8 10h10.4M10 4.8c1.6 1.6 2.4 3.3 2.4 5.2s-.8 3.6-2.4 5.2M10 4.8C8.4 6.4 7.6 8.1 7.6 10s.8 3.6 2.4 5.2"/></g>"#,
            number(ICON_SIZE / 20.0)
        ),
    };
    format!(
        r#"<g aria-hidden="true" data-brand-mark="{}" class="brand-mark" transform="translate({} {})"><rect width="{size}" height="{size}" rx="4" class="brand-mark-badge"/>{content}<rect width="{size}" height="{size}" rx="4" class="brand-mark-frame"/></g>"#,
        escape(icon),
        number(x),
        number(y),
        size = number(ICON_SIZE)
    )
}

/// Frames a node lies in, as their numbers in the order the frames are drawn: hover dims the frames that hold
/// no bright node.
fn frames_around(node: &NodeGeometry, frames: &[FrameGeometry]) -> String {
    frames
        .iter()
        .enumerate()
        .filter(|(_, frame)| {
            frame.x <= node.x
                && frame.y <= node.y
                && node.x + node.width <= frame.x + frame.width
                && node.y + node.height <= frame.y + frame.height
        })
        .map(|(index, _)| index.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Node picture: the markup of its file fitted into the square `inset` inside it and centred in it. A group with a
/// transform, not a nested `<svg>`: the theme rules are written for `svg` and would give a nested one the light
/// theme.
fn render_picture(picture: &PictureGeometry, icons: &IconFolder, inset: f64) -> String {
    let Ok(file) = icons.picture(&picture.name) else {
        return String::new();
    };
    let [left, top, width, height] = file.view_box;
    let side = picture.size - 2.0 * inset;
    let scale = side / width.max(height);
    format!(
        r#"<g aria-hidden="true" data-node-picture="{}" class="node-picture" transform="translate({} {}) scale({})">{}</g>"#,
        escape(&picture.name),
        number(picture.x + (picture.size - width * scale) / 2.0 - left * scale),
        number(picture.y + (picture.size - height * scale) / 2.0 - top * scale),
        number4(scale),
        file.content
    )
}

/// Text of a table cell: its bold runs are pieces of a heavier weight, the rest is plain. A cell whose tags are
/// broken is drawn as it is written.
fn render_cell(cell: &str) -> String {
    let Ok(runs) = text::cell_runs(cell) else {
        return escape(cell);
    };
    runs.iter()
        .map(|run| match run.bold {
            true => format!(r#"<tspan font-weight="{TABLE_BOLD_WEIGHT}">{}</tspan>"#, escape(&run.text)),
            false => escape(&run.text),
        })
        .collect()
}

/// Weight of a bold run of a table cell.
const TABLE_BOLD_WEIGHT: u32 = 700;

/// Table of a node: a rule under the top block in the colour of the node border, paler, then the columns, each
/// one text element with a piece per cell — the first column in the colour of the name, the others muted. An
/// empty cell draws nothing. The colours come from the classes every picture has: no style rule of its own.
fn render_table(node: &NodeGeometry, table: &TableGeometry, types: &NodeTypes) -> String {
    let rule = node.y + table.top_height;
    let mut markup = format!(
        r#"<g class="s-{}" font-size="{}"><path d="M{} {}H{}" stroke="currentcolor" stroke-opacity="0.45" fill="none"/>"#,
        if types.contains_key(&node.node_type) { escape(&node.node_type) } else { "muted".to_string() },
        number(table.size),
        number(node.x),
        number(rule),
        number(node.x + node.width),
    );
    for (column, x) in table.columns.iter().enumerate() {
        let cells: String = table
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.get(column).is_some_and(|cell| !cell.is_empty()))
            .map(|(index, row)| {
                format!(
                    r#"<tspan x="{}" y="{}">{}</tspan>"#,
                    number(*x),
                    number(table.y + index as f64 * table.step),
                    render_cell(&row[column])
                )
            })
            .collect();
        if !cells.is_empty() {
            let class = if column == 0 { "t-primary" } else { "t-muted" };
            let _ = write!(markup, r#"<text class="{class}">{cells}</text>"#);
        }
    }
    markup + "</g>"
}

/// `trunk` — the markup of the trunk of a node of a sequence with its bars: it lies in the group of its node,
/// under the node, so it is bright and dimmed with the node by the rules every picture has, and the pointer on it
/// is the pointer on the node. The link of such a node is inside the group, around the box alone: a click on
/// the trunk or on a bar follows no link.
/// Cut lower right corner of a node: a triangle inside the border, its legs along the right and bottom sides
/// from the vertex, its hypotenuse at 45° in the stroke colour of the type. `auto` fills it with the stroke
/// colour, `empty` with the canvas colour, a hex value with that colour. The border is left as it is: the fill
/// follows the smooth corner a quarter of the border width inside, under the inner half of the border, so no seam
/// shows between them. `cut` is the length of the legs from the vertex of the box.
fn render_corner(node: &NodeGeometry, corner: &str, cut: f64, types: &NodeTypes) -> String {
    let (right, bottom) = (node.x + node.width, node.y + node.height);
    let inset = NODE_BORDER_WIDTH / 4.0;
    let (inner_right, inner_bottom) = (right - inset, bottom - inset);
    let extent = NODE_CORNER_RADIUS * SMOOTH_EXTENT - inset;
    let handle = extent * SMOOTH_HANDLE;
    let leg = cut - inset;
    let n = number;
    let fill = format!(
        "M {} {} L {} {} C {} {} {} {} {} {} L {} {} Z",
        n(inner_right), n(inner_bottom - leg),
        n(inner_right), n(inner_bottom - extent),
        n(inner_right), n(inner_bottom - handle), n(inner_right - handle), n(inner_bottom), n(inner_right - extent), n(inner_bottom),
        n(inner_right - leg), n(inner_bottom),
    );
    let paint = match corner {
        "auto" => format!(r#"class="{}""#, accent_class(&node.node_type, types)),
        "empty" => r#"class="c-canvas""#.to_string(),
        color => format!(r#"fill="{}""#, escape(color)),
    };
    let tone = if types.contains_key(&node.node_type) { node.node_type.as_str() } else { "muted" };
    format!(
        r#"<path d="{fill}" {paint}/><path d="M {} {} L {} {}" class="node-corner s-{tone}" stroke-width="{}"/>"#,
        n(right), n(bottom - cut),
        n(right - cut), n(bottom),
        n(NODE_BORDER_WIDTH),
    )
}

/// Colour class suffix of a node type: the type, or `muted` for a type the picture does not define.
fn node_tone<'a>(node_type: &'a str, types: &NodeTypes) -> &'a str {
    if types.contains_key(node_type) { node_type } else { "muted" }
}

/// The lit face of a node: its own outline filled with the gradient of its type — no clip path — and a thin light
/// line `inset` under the top edge, where the edge is straight between the corners.
fn render_lit(node: &NodeGeometry, inset: f64, types: &NodeTypes) -> String {
    let wash = format!(
        r#"<path d="{}" fill="url(#lit-{})" class="lit"/>"#,
        smooth_rect_short(node.x, node.y, node.width, node.height, NODE_CORNER_RADIUS),
        node_tone(&node.node_type, types)
    );
    let extent = (NODE_CORNER_RADIUS * SMOOTH_EXTENT).min(node.width / 2.0).min(node.height / 2.0);
    let (left, right) = (node.x + extent, node.x + node.width - extent);
    match right > left {
        true => format!(r#"{wash}<path d="M{} {}H{}" class="lit-line"/>"#, number(left), number(node.y + inset), number(right)),
        false => wash,
    }
}

/// The gradients of a lit face, one for each colour of node `tones`: down the box of a face, a white wash at the
/// top, clear at the middle, a shade at the foot. The stops take their colours and opacities from the styles of the
/// theme, the shade of the light theme the colour of the type through the class of the gradient.
fn lit_gradients<'a>(tones: impl Iterator<Item = &'a str>) -> String {
    tones
        .collect::<std::collections::BTreeSet<_>>()
        .iter()
        .map(|tone| {
            format!(
                r#"<linearGradient id="lit-{tone}" class="s-{tone}" x2="0" y2="1"><stop class="lit-wash"/><stop offset="0.5" class="lit-clear"/><stop offset="1" class="lit-shade"/></linearGradient>"#
            )
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

/// The styles of a lit face, only in a picture that has one: the opacities of the wash, the shade and the line of
/// each theme, the colour of the shade — the type in the light theme, black in the dark one — and the `width` of
/// the line.
fn lit_css(width: f64) -> String {
    let dark = "--lit-wash: 0.1; --lit-shade: 0.2; --lit-tone: #000; --lit-line: 0.3;";
    format!(
        "svg, svg[data-theme=\"light\"] {{ --lit-wash: 0.6; --lit-shade: 0.1; --lit-tone: currentcolor; --lit-line: 0.95; }}\nsvg[data-theme=\"dark\"] {{ {dark} }}\n@media (prefers-color-scheme: dark) {{\n  svg:not([data-theme]) {{ {dark} }}\n}}\n\
         .lit-wash {{ stop-color: #fff; stop-opacity: var(--lit-wash); }}\n.lit-clear {{ stop-color: #fff; stop-opacity: 0; }}\n.lit-shade {{ stop-color: var(--lit-tone); stop-opacity: var(--lit-shade); }}\n\
         .lit {{ pointer-events: none; }}\n.lit-line {{ fill: none; stroke: #fff; stroke-opacity: var(--lit-line); stroke-width: {}; stroke-linecap: round; pointer-events: none; }}\n",
        number(width)
    )
}

/// The volume of a node as it is drawn: none, a tile that reaches `depth` pixels below the face, or a stack — two
/// more cards behind the face, each `step` pixels down and right of the one in front of it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Body {
    Flat,
    Tile(f64),
    Stack(f64),
}

impl Body {
    fn of(volume: Volume, settings: &RenderSettings) -> Body {
        let [thin, thick] = settings.node_volume_depths;
        match volume {
            Volume::Flat => Body::Flat,
            Volume::Thin => Body::Tile(thin),
            Volume::Thick => Body::Tile(thick),
            Volume::Stack => Body::Stack(settings.node_stack_step),
        }
    }

    /// How far the volume reaches past the face, `[right, down]`, in pixels.
    fn reach(self) -> [f64; 2] {
        match self {
            Body::Flat => [0.0, 0.0],
            Body::Tile(depth) => [0.0, depth],
            Body::Stack(step) => [2.0 * step, 2.0 * step],
        }
    }
}

/// The volume of a node, under its face. A tile: of the outline of the face swept down, the part that shows below
/// the face — the two short sides, the rounded corners and the bottom — as one open path, filled with the gradient
/// of its colour and width and outlined in the stroke of the type; the open top is not stroked and the face covers
/// what the fill closes. A stack: the far card, then the near one, each the outline of the face in its tone of the
/// type, outlined in the stroke of the type.
fn render_volume(node: &NodeGeometry, tone: &str, body: Body) -> Option<String> {
    let (x, y, width, height) = (node.x, node.y, node.width, node.height);
    match body {
        Body::Flat => None,
        Body::Tile(depth) => {
            let extent = (NODE_CORNER_RADIUS * SMOOTH_EXTENT).min(width / 2.0).min(height / 2.0);
            let handle = extent * SMOOTH_HANDLE;
            let side = extent - handle;
            let path = short_path(&[
                ('M', &[x + width, y + height - extent]),
                ('v', &[depth]),
                ('c', &[0.0, side, -handle, extent, -extent, extent]),
                ('h', &[2.0 * extent - width]),
                ('c', &[-side, 0.0, -extent, -handle, -extent, -extent]),
                ('v', &[-depth]),
            ]);
            Some(format!(r#"<path d="{path}" fill="url(#{})" class="v-edge s-{tone}"/>"#, tile_gradient(tone, width)))
        }
        Body::Stack(step) => Some(
            [(2.0, 'f'), (1.0, 'n')]
                .map(|(cards, card)| {
                    format!(
                        r#"<path d="{}" class="v-card v{card}-{tone} s-{tone}"/>"#,
                        smooth_rect_short(x + cards * step, y + cards * step, width, height, NODE_CORNER_RADIUS)
                    )
                })
                .join(""),
        ),
    }
}

/// The id of the gradient of the tiles of colour `tone` and `width`.
fn tile_gradient(tone: &str, width: f64) -> String {
    format!("v-{tone}-{}", number(width))
}

/// The gradients of the tiles, one for each colour and width of the nodes with a tile: across the box of a tile, the
/// rim tone at its left edge passes to the bottom tone where the left corner ends, the bottom tone holds to where
/// the right corner starts and passes to the right tone at the right edge — light from the top left. The stops take
/// the tones of the theme.
fn tile_gradients<'a>(tiles: impl Iterator<Item = (&'a str, f64)>) -> String {
    let tiles: BTreeMap<String, (&str, f64)> = tiles.map(|(tone, width)| (tile_gradient(tone, width), (tone, width))).collect();
    tiles
        .iter()
        .map(|(id, (tone, width))| {
            let corner = (NODE_CORNER_RADIUS * SMOOTH_EXTENT).min(width / 2.0) / width;
            format!(
                r#"<linearGradient id="{id}"><stop style="stop-color:var(--{tone}-rim)"/><stop offset="{}" style="stop-color:var(--{tone}-bottom)"/><stop offset="{}" style="stop-color:var(--{tone}-bottom)"/><stop offset="1" style="stop-color:var(--{tone}-right)"/></linearGradient>"#,
                share(corner),
                share(1.0 - corner)
            )
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

/// The tones of the sides of colour `tone` in the light and the dark theme, from the colours of its type and the
/// mask of the theme. A type the picture does not define is muted: the muted text colour for its stroke, no fill.
/// A colour that cannot be read gives its stroke to every tone.
fn side_tones(tone: &str, types: &NodeTypes, settings: &RenderSettings) -> [crate::tones::Tones; 2] {
    let themes = [
        light_variables(STYLE_CSS),
        theme_variables(STYLE_CSS, "svg[data-theme=\"dark\"] {"),
    ];
    let variable = |theme: usize, name: &str| themes[theme].get(name).cloned().unwrap_or_default();
    [0, 1].map(|theme| {
        let (fill, stroke) = match types.get(tone) {
            Some(style) => {
                let colors = if theme == 0 { &style.light } else { &style.dark };
                (colors.fill.clone(), colors.stroke.clone())
            }
            None => ("rgba(0, 0, 0, 0)".to_string(), variable(theme, "--text-muted")),
        };
        let mask = variable(theme, "--mask");
        let tones = match theme {
            0 => crate::tones::light(&fill, &stroke, &mask, settings.node_side_light, settings.node_stack_light_shade),
            _ => crate::tones::dark(&fill, &stroke, &mask, settings.node_side_dark, settings.node_side_dark_chroma),
        };
        tones.unwrap_or_else(|| std::array::from_fn(|_| stroke.clone()))
    })
}

/// The styles of the volume, only in a picture that has one: for every colour of the nodes with a volume, its tones
/// in each theme — the rim, the right side and the bottom of a tile, the near and the far card of a stack — and the
/// classes that fill the cards; the outline of a tile — the stroke of the type, quieter and thinner in the dark
/// theme — and of a card.
fn volume_css(colors: &BTreeMap<&str, ([bool; 2], [crate::tones::Tones; 2])>) -> String {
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
    let mut css = format!(
        "svg, svg[data-theme=\"light\"] {{ {light} }}\nsvg[data-theme=\"dark\"] {{ {dark} }}\n@media (prefers-color-scheme: dark) {{\n  svg:not([data-theme]) {{ {dark} }}\n}}\n"
    );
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

/// The lines as they are drawn over the volumes: an end of a line on the bottom of a node with a volume moves down
/// onto the bottom of the volume, an end on the right side of a stack moves right onto its right side — the end
/// with the head and the start alike. `volumes` — the box of every node with a volume and how far the volume
/// reaches, `[right, down]`. An end moves only along its piece of the line and not past the other end of it.
fn landed(points: &[[f64; 2]], volumes: &[(Rect, [f64; 2])]) -> Vec<[f64; 2]> {
    let mut points = points.to_vec();
    let last = points.len() - 1;
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    for (end, next) in [(0, 1), (last, last.saturating_sub(1))] {
        let ([x, y], [next_x, next_y]) = (points[end], points[next]);
        for &([left, top, right, bottom], [aside, down]) in volumes {
            if down > 0.0 && near(y, bottom) && left - 0.5 <= x && x <= right + 0.5 && near(next_x, x) && next_y > y + down {
                points[end][1] += down;
                break;
            }
            if aside > 0.0 && near(x, right) && top - 0.5 <= y && y <= bottom + 0.5 && near(next_y, y) && next_x > x + aside {
                points[end][0] += aside;
                break;
            }
        }
    }
    points
}

/// `shadow` — the element that casts the shadow of the node goes first in its group: under the trunk and the box.
/// `lit` — the inset of the light line of a lit face: the face is lit over its fill, border and corner, under its
/// picture and texts; `None` — a plain face. `volume` — the volume under the face, over the trunk.
#[allow(clippy::too_many_arguments)]
fn render_node(node: &NodeGeometry, frames: &[FrameGeometry], icons: &IconFolder, types: &NodeTypes, corner_cut: f64, trunk: Option<String>, shadow: bool, lit: Option<f64>, volume: Body) -> String {
    // A node of a dashed or dotted border is one that is not there yet: no shadow, no light.
    let real = node.line == LineStyle::Solid;
    let (shadow, lit) = (shadow && real, lit.filter(|_| real));
    // The text is centred in the node; beside a picture it starts one pad after the picture.
    let (text_x, anchor) = match &node.picture {
        Some(picture) => (number(picture.x + picture.size + text::NODE_PICTURE_PAD), ""),
        None => (number(node.x + node.width / 2.0), r#" text-anchor="middle""#),
    };
    // Name and description lines form one block centred in the space above the technology; without a description
    // the name sits slightly below the middle, as before.
    let description_lines: Vec<&str> = node
        .description
        .as_ref()
        .map(|description| description.text.lines().collect())
        .unwrap_or_default();
    let step = text::NODE_DESCRIPTION_LINE_STEP;
    let name_lines: Vec<&str> = node.name.text.lines().collect();
    let name_step = node.name.size + text::NODE_NAME_LINE_GAP;
    let name_height = node.name.size + (name_lines.len() as f64 - 1.0) * name_step;
    // The texts of a node with a table stand in its top block, as in a node that high.
    let top_height = node.table.as_ref().map_or(node.height, |table| table.top_height);
    let below = match (&node.table, &node.technology) {
        (Some(_), None) => text::NODE_TABLE_TOP_ROOM,
        _ => text::NODE_TECHNOLOGY_ROOM,
    };
    let (area_top, area_bottom) = (node.y + 4.0, node.y + top_height - below);
    let block_height = name_height + 4.0 + description_lines.len() as f64 * step;
    let block_top = area_top + (area_bottom - area_top - block_height) / 2.0;
    let name_y = if description_lines.is_empty() {
        node.y + top_height / 2.0 + 4.0 - (name_height - node.name.size) / 2.0
    } else {
        block_top + node.name.size * 0.8
    };
    // The node reads as its texts to a screen reader. An attribute, not a <title> element: a browser shows a
    // <title> as a tooltip of its own over the hover highlighting.
    let title: Vec<String> = [
        Some(&node.name),
        node.description.as_ref(),
        node.technology.as_ref(),
    ]
    .iter()
    .flatten()
    .map(|line| line.text.replace('\n', " "))
    .collect();
    let face = smooth_rect(node.x, node.y, node.width, node.height, NODE_CORNER_RADIUS);
    let mut parts: Vec<String> = Vec::new();
    parts.extend(render_volume(node, node_tone(&node.node_type, types), volume));
    parts.extend([
        format!(r#"<path d="{face}" class="c-mask"/>"#),
        format!(
            r#"<path d="{face}" class="{}{}" stroke-width="{}"/>"#,
            fill_class(&node.node_type, types),
            node.line.class(),
            number(NODE_BORDER_WIDTH)
        ),
    ]);
    if let Some(corner) = &node.corner {
        parts.push(render_corner(node, corner, corner_cut, types));
    }
    if let Some(inset) = lit {
        parts.push(render_lit(node, inset, types));
    }
    // The picture stands in for the small type icon.
    parts.push(match &node.picture {
        Some(picture) => render_picture(picture, icons, text::NODE_PICTURE_INSET),
        None => render_type_mark(&node.node_type, types, node.x + 6.0, node.y + 6.0),
    });
    if let Some(icon) = &node.icon {
        parts.push(render_icon(
            icon,
            icons,
            node.x + node.width - 22.0,
            node.y + 6.0,
        ));
    }
    for (index, line) in name_lines.iter().enumerate() {
        parts.push(format!(
            r#"<text x="{text_x}" y="{}" class="t-primary" font-size="{}" font-weight="600"{anchor}>{}</text>"#,
            number(name_y + index as f64 * name_step),
            number(node.name.size),
            escape(line)
        ));
    }
    if let Some(description) = &node.description {
        for (index, line) in description_lines.iter().enumerate() {
            parts.push(format!(
                r#"<text x="{text_x}" y="{}" class="t-muted" font-size="{}"{anchor}>{}</text>"#,
                number(block_top + name_height + 4.0 + index as f64 * step + step * 0.8),
                number(description.size),
                escape(line)
            ));
        }
    }
    if let Some(technology) = &node.technology {
        parts.push(format!(
            r#"<text x="{text_x}" y="{}" class="{}" font-size="{}"{anchor}>{}</text>"#,
            number(node.y + top_height - 8.0),
            accent_class(&node.node_type, types),
            number(technology.size),
            escape(&technology.text)
        ));
    }
    if let Some(table) = &node.table {
        parts.push(render_table(node, table, types));
    }
    let body = parts.join("\n    ");
    let (body, link) = match trunk {
        Some(trunk) => (format!("{trunk}\n    {}", wrap_in_link(node.href.as_deref(), body)), None),
        None => (body, node.href.as_deref()),
    };
    let body = match shadow {
        true => format!("{}\n    {body}", render_shadow(node, volume)),
        false => body,
    };
    node_group(node, &frames_around(node, frames), &title, &body, link)
}

/// The group of a node: what the hover script finds it by, the numbers of the frames it lies in, its texts for a
/// screen reader, its body; in a link when `link` is given.
fn node_group(node: &NodeGeometry, frames: &str, title: &[String], body: &str, link: Option<&str>) -> String {
    let group = format!(
        "<g id=\"node-{id}\" data-node-id=\"{id}\" data-node-label=\"{}\" data-node-kind=\"{}\" data-node-frames=\"{}\" aria-label=\"{}\"{} tabindex=\"0\">\n    {}\n  </g>",
        escape(&node.name.text.replace('\n', " ")),
        escape(&node.node_type),
        frames,
        escape(&title.join(" · ")),
        has_link(node.href.as_deref()),
        body,
        id = escape(&node.id)
    );
    wrap_in_link(link, group)
}

/// The lines of a label of a Gantt chart in its box, centred on it from top to bottom. `look` — the attributes of the text: its class, the colour and the halo, and its
/// weight.
fn gantt_text(label: &TextBoxGeometry, lines: &[String], step: f64, look: &str) -> Vec<String> {
    let top = label.y + (label.height - (lines.len() as f64 - 1.0) * step) / 2.0 + label.size * BASELINE_DROP;
    let x = label.x;
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            format!(
                r#"<text x="{}" y="{}" {look} font-size="{}">{}</text>"#,
                number(x),
                number(top + index as f64 * step),
                number(label.size),
                escape(line)
            )
        })
        .collect()
}

/// The cut of a bar end at `x` from `from` to `to`: a wave of half-waves three times as long as `depth`, as a cut
/// is drawn on a drawing.
fn wave(x: f64, from: f64, to: f64, depth: f64) -> String {
    let count = ((to - from).abs() / (WAVE_HALF_LENGTH * depth)).round().max(WAVE_HALVES_MIN) as usize;
    let step = (to - from) / count as f64;
    (0..count)
        .map(|index| {
            let side = if index % 2 == 0 { depth } else { -depth };
            let middle = from + step * (index as f64 + 0.5);
            format!(" Q {} {} {} {}", number(x + side), number(middle), number(x), number(from + step * (index + 1) as f64))
        })
        .collect()
}

/// The outline of a node of a Gantt chart: a bar with a pointed end, its start notched back to back with the bar
/// before it, an end beyond the scale cut with a wave, or a diamond.
fn gantt_outline(node: &NodeGeometry, item: &GanttItem, wave_depth: f64) -> String {
    let (left, top, right, bottom) = (node.x, node.y, node.x + node.width, node.y + node.height);
    let middle = (top + bottom) / 2.0;
    let to = |[x, y]: [f64; 2]| format!(" L {} {}", number(x), number(y));
    match item.shape {
        GanttShape::Bar { point, notch, cut_left, cut_right } => {
            let mut shape = format!("M {} {}", number(left), number(top));
            match cut_right {
                true => shape += &(to([right, top]) + &wave(right, top, bottom, wave_depth)),
                false => shape += &[[right - point, top], [right, middle], [right - point, bottom]].map(to).concat(),
            }
            shape += &to([left, bottom]);
            if cut_left {
                shape += &wave(left, bottom, top, wave_depth);
            } else if notch {
                shape += &to([left + point, middle]);
            }
            shape + " Z"
        }
        GanttShape::Diamond => format!("M {} {}", number((left + right) / 2.0), number(top)) + &[[right, middle], [(left + right) / 2.0, bottom], [left, middle]].map(to).concat() + " Z",
    }
}

/// A node of a Gantt chart: its outline over a plate that hides the lines under it, with its label inside or
/// beside it. `tint` — the tint of its band: the halo of a label beside the shape. `lit` — as for every node: the
/// light line runs along the top edge of a bar. The shadows of the nodes lie in a layer of their own, under them
/// all: the shadow of one bar falls on no other.
#[allow(clippy::too_many_arguments)]
fn render_gantt_node(node: &NodeGeometry, item: &GanttItem, gantt: &GanttGeometry, types: &NodeTypes, icons: &IconFolder, tint: u8, lit: Option<f64>) -> String {
    let (left, top, right) = (node.x, node.y, node.x + node.width);
    let shape = gantt_outline(node, item, gantt.wave);
    let lit = lit.filter(|_| node.line == LineStyle::Solid);
    // A milestone is a stage of the project: its label is bold, its diamond drawn with a heavier line.
    let (weight, line) = match item.shape {
        GanttShape::Diamond => (format!(r#" font-weight="{MILESTONE_WEIGHT}""#), MILESTONE_LINE),
        GanttShape::Bar { .. } => (String::new(), BAR_LINE),
    };
    let class = match item.place {
        LabelPlace::Inside => format!(r#"class="g-label"{weight}"#),
        _ => format!(r#"class="g-label g-halo-{tint}"{weight}"#),
    };
    let mut parts = vec![
        format!(r#"<path d="{shape}" class="c-mask"/>"#),
        format!(r#"<path d="{shape}" class="{}{}" stroke-width="{}"/>"#, fill_class(&node.node_type, types), node.line.class(), number(line)),
    ];
    // The part done: the outline again in the line colour of the status, light enough for the label, clipped to
    // the left part of the bar.
    if let Some(done) = item.progress.filter(|done| *done > 0.0) {
        let id = format!("progress-{}", escape(&node.id));
        parts.push(format!(
            r#"<clipPath id="{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><path d="{shape}" class="g-progress s-{}" clip-path="url(#{id})"/>"#,
            number(left),
            number(top),
            number(node.width * done),
            number(node.height),
            node_tone(&node.node_type, types)
        ));
    }
    if let Some(inset) = lit {
        parts.push(format!(r#"<path d="{shape}" fill="url(#lit-{})" class="lit"/>"#, node_tone(&node.node_type, types)));
        if let GanttShape::Bar { point, cut_right, .. } = item.shape {
            let end = right - if cut_right { gantt.wave } else { point } - inset;
            parts.push(format!(r#"<path d="M{} {}H{}" class="lit-line"/>"#, number(left + inset), number(top + inset), number(end)));
        }
    }
    // The small picture of a bar is drawn to its edges.
    parts.extend(item.picture.as_ref().map(|picture| render_picture(picture, icons, 0.0)));
    parts.extend(gantt_text(&item.label, &item.lines, gantt.line_step, &class));
    let title: Vec<String> = std::iter::once(&node.name).chain(node.description.as_ref()).map(|line| line.text.clone()).collect();
    // The bands the node lies in are its frames: hover dims the others.
    let bands = gantt
        .bands
        .iter()
        .enumerate()
        .filter(|(_, band)| band.y <= node.y + GANTT_SLIVER && node.y + node.height <= band.y + band.height + GANTT_SLIVER)
        .map(|(index, _)| index.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    node_group(node, &bands, &title, &parts.join("\n    "), node.href.as_deref())
}

/// The label of a group of a Gantt chart: as the name of a node, its description as the description of a node.
const GROUP_LOOK: &str = r#"class="t-primary" font-weight="600""#;
/// The weight of the label of a milestone, and the stroke of its diamond: a stage of the project stands out.
const MILESTONE_WEIGHT: &str = "600";
const MILESTONE_LINE: f64 = 2.0;
/// The stroke of a bar of a Gantt chart: thinner than that of a node, as the bar is.
const BAR_LINE: f64 = 1.0;
/// The baseline of a line of text below its middle, in its font size.
const BASELINE_DROP: f64 = 0.35;
/// A half-wave of the cut of a bar end is this many times its depth long; a cut has two half-waves at least.
const WAVE_HALF_LENGTH: f64 = 3.0;
const WAVE_HALVES_MIN: f64 = 2.0;
/// Two boxes closer than this, in pixels, meet: edges after rounding.
const GANTT_SLIVER: f64 = 0.01;

/// What a Gantt chart draws under its nodes and arrows: the bands of the groups, the borders of the periods, the
/// header, the labels and the descriptions of the groups and the today line with the periods for its script. The
/// bands are the frames of the hover script, each a path and a title in the same order: a band without a label has
/// an empty title.
fn render_gantt_backdrop(gantt: &GanttGeometry, bottom: f64, icons: &IconFolder) -> String {
    let mut parts: Vec<String> = Vec::new();
    for band in &gantt.bands {
        parts.push(format!(
            r#"<path d="M {} {} h {} v {} h -{} Z" class="g-band-{}" data-frame-id="{}"/>"#,
            number(band.x),
            number(band.y),
            number(band.width),
            number(band.height),
            number(band.width),
            band.tint,
            escape(band.container.as_deref().unwrap_or(""))
        ));
    }
    let top = gantt.header_y;
    let right = gantt.periods.last().map_or(0.0, |period| period.x + period.width);
    // The edges of the outer groups, above and under them, are darker lines across the chart, as the edges of the
    // periods of the next order.
    for band in gantt.bands.iter().filter(|band| band.turned) {
        for y in [band.y, band.y + band.height] {
            parts.push(format!(r#"<path d="M {} {y} L {} {y}" class="g-grid g-major"/>"#, number(band.x), number(right), y = number(y)));
        }
    }
    // The edges of the periods; those of the scale and of the periods of the next order are darker.
    for (x, major) in gantt.periods.iter().map(|period| (period.x, period.major)).chain(std::iter::once((right, true))) {
        let class = if major { "g-grid g-major" } else { "g-grid" };
        parts.push(format!(r#"<path d="M {x} {} L {x} {}" class="{class}"/>"#, number(top), number(bottom), x = number(x)));
    }
    for period in &gantt.periods {
        parts.push(format!(
            r#"<text x="{}" y="{}" class="g-period" font-size="{}" text-anchor="middle">{}</text>"#,
            number(period.x + period.width / 2.0),
            number(top + gantt.header_height / 2.0 + gantt.font * BASELINE_DROP),
            number(gantt.font),
            escape(&period.label)
        ));
    }
    for band in &gantt.bands {
        let title = |text: String| format!(r#"<g data-frame-title="{}">{text}</g>"#, escape(band.container.as_deref().unwrap_or("")));
        let Some(label) = &band.label else {
            parts.push(title(String::new()));
            continue;
        };
        let text = match band.turned {
            true => {
                let (x, y) = (label.x + label.width / 2.0 + label.size * BASELINE_DROP, label.y + label.height / 2.0);
                format!(
                    r#"<text x="{x}" y="{y}" {GROUP_LOOK} font-size="{}" text-anchor="middle" transform="rotate(-90 {x} {y})">{}</text>"#,
                    number(label.size),
                    escape(&band.lines.join(" ")),
                    x = number(x),
                    y = number(y)
                )
            }
            false => gantt_text(label, &band.lines, gantt.group_line_step, GROUP_LOOK).join(""),
        };
        let description = band.description.as_ref().map_or(Vec::new(), |about| gantt_text(about, &band.description_lines, gantt.line_step, r#"class="t-muted""#));
        let picture = band.picture.as_ref().map(|picture| render_picture(picture, icons, text::NODE_PICTURE_INSET)).unwrap_or_default();
        parts.push(wrap_in_link(band.href.as_deref(), title(picture + &text + &description.join(""))));
    }
    let periods = gantt
        .periods
        .iter()
        .map(|period| format!("{},{},{},{}", period.start, period.length, number(period.x), number(period.width)))
        .collect::<Vec<_>>()
        .join(" ");
    // The line from the top of the header, as the borders of the periods, to the foot of the last band, with a
    // triangle inside each end: down from the top, up from the foot.
    let chart_bottom = gantt.bands.iter().map(|band| band.y + band.height).fold(top + gantt.header_height, f64::max);
    // A day the spec fixes stays: the script moves only a line drawn on the day of drawing.
    let (x, hidden) = match &gantt.today {
        Some(today) => (today.x, ""),
        None if gantt.today_fixed => return layer("Gantt chart", parts),
        None => (gantt.periods[0].x, r#" display="none""#),
    };
    let (width, mark) = (gantt.today_width, gantt.today_mark);
    let periods = if gantt.today_fixed { String::new() } else { format!(r#" data-today-periods="{periods}""#) };
    // An equilateral triangle: its depth is √3/2 of its side.
    let (half, depth) = (mark / 2.0, mark * 3f64.sqrt() / 2.0);
    let triangle = |tip: f64, base: f64| format!(r#"<path d="M {} {} L {} {} L {} {} Z" class="g-today-mark"/>"#, number(x - half), number(base), number(x + half), number(base), number(x), number(tip));
    parts.push(format!(
        r#"<g{periods} data-today-x="{x}"{hidden}><line x1="{x}" y1="{}" x2="{x}" y2="{}" class="g-today" stroke-width="{}"/>{}{}</g>"#,
        number(top),
        number(chart_bottom),
        number(width),
        triangle(top + depth, top),
        triangle(chart_bottom - depth, chart_bottom),
        x = number(x)
    ));
    layer("Gantt chart", parts)
}

/// A frame without a type is neutral. A typed frame takes the stroke of its type and the type's node fill made
/// paler by `fill_opacity`: nested frames add up, so the nesting stays visible. Nodes are not affected: each has
/// an opaque plate under its own fill. A block of steps of a sequence is the same frame; it names its steps: the
/// hover of blocks lights it by them.
fn render_frame(frame: &FrameGeometry, types: &NodeTypes, fill_opacity: f64) -> String {
    let colors = match frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
        Some(kind) => format!(r#"c-{kind}{}" fill-opacity="{}"#, frame.line.class(), number(fill_opacity)),
        None => format!("c-region{}", frame.line.class()),
    };
    let steps = match frame.steps.is_empty() {
        true => String::new(),
        false => format!(r#" data-frame-steps="{}""#, escape(&serde_json::to_string(&frame.steps).unwrap_or_default())),
    };
    format!(
        r#"<path data-frame-id="{}"{steps} d="{}" class="{colors}" stroke-width="1"/>"#,
        escape(&frame.id),
        smooth_rect(frame.x, frame.y, frame.width, frame.height, 12.0),
    )
}

/// Label plate. With a background it masks what lies under the text; without one it is invisible and only
/// catches the cursor, so hover and links work over the same area either way. `page` — the plate takes the colour
/// of the page, not of the mask of a node: the plate of a sequence, which lies on the page or on blocks of steps.
fn render_plate(text_box: &TextBoxGeometry, background: bool, page: bool) -> String {
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" {}/>"#,
        number(text_box.x),
        number(text_box.y),
        number(text_box.width),
        number(text_box.height),
        match (background, page) {
            (true, false) => r#"class="c-mask""#,
            (true, true) => r#"class="c-canvas""#,
            (false, _) => r#"fill="none" pointer-events="all""#,
        }
    )
}

/// The colour of a plate that lies inside blocks of steps of a sequence: over the plate in the colour of the
/// page, the fill of every frame in `around` — outer frames first, as they are drawn — so the plate has the
/// colour of what surrounds it. A layer names its frame: the styles dim it with the frame, and the hover of
/// blocks lights it with the frame, so the plate keeps the colour of its surroundings under a hover too.
fn plate_layers<'a>(text_box: &TextBoxGeometry, around: impl Iterator<Item = &'a FrameGeometry>, types: &NodeTypes, fill_opacity: f64) -> String {
    let layer = |frame: &FrameGeometry| {
        let colors = match frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
            Some(kind) => format!(r#"c-{kind}" fill-opacity="{}"#, number(fill_opacity)),
            None => "c-region".to_string(),
        };
        format!(
            r#"<rect data-frame-id="{}" x="{}" y="{}" width="{}" height="{}" rx="3" class="{colors}" stroke-width="0"/>"#,
            escape(&frame.id),
            number(text_box.x),
            number(text_box.y),
            number(text_box.width),
            number(text_box.height)
        )
    };
    around.map(layer).collect()
}

fn rect_of(text_box: &TextBoxGeometry, margin: f64) -> Rect {
    [
        text_box.x - margin,
        text_box.y - margin,
        text_box.x + text_box.width + margin,
        text_box.y + text_box.height + margin,
    ]
}

/// A straight line piece as a rectangle half a stroke wide on each side.
fn line_rect(start: [f64; 2], end: [f64; 2]) -> Rect {
    const HALF_STROKE: f64 = 0.75;
    [
        start[0].min(end[0]) - HALF_STROKE,
        start[1].min(end[1]) - HALF_STROKE,
        start[0].max(end[0]) + HALF_STROKE,
        start[1].max(end[1]) + HALF_STROKE,
    ]
}

/// The label of relation `own` lies over something drawn: a relation line (its own included — a line under the
/// text makes it unreadable), a trunk, a frame border, a node, another relation label or a frame title.
fn label_lies_over(geometry: &GeometryFile, own: usize, margin: f64) -> bool {
    let Some(label) = &geometry.edges[own].label else {
        return false;
    };
    let area = rect_of(&label.text_box, margin);
    let lines = geometry
        .edges
        .iter()
        .flat_map(|edge| edge.points.windows(2).map(|pair| line_rect(pair[0], pair[1])));
    let borders = geometry.frames.iter().flat_map(|frame| {
        let (left, top, right, bottom) = (frame.x, frame.y, frame.x + frame.width, frame.y + frame.height);
        [
            line_rect([left, top], [right, top]),
            line_rect([left, bottom], [right, bottom]),
            line_rect([left, top], [left, bottom]),
            line_rect([right, top], [right, bottom]),
        ]
    });
    let nodes = geometry
        .nodes
        .iter()
        .map(|node| [node.x, node.y, node.x + node.width, node.y + node.height]);
    let labels = geometry
        .edges
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != own)
        .filter_map(|(_, edge)| edge.label.as_ref())
        .map(|other| rect_of(&other.text_box, 0.0));
    let titles = geometry.frames.iter().map(|frame| rect_of(&frame.title, 0.0));
    let trunks = geometry.trunks.iter().map(|trunk| line_rect(trunk.from, trunk.to));
    lines
        .chain(trunks)
        .chain(geometry.activations.iter().map(bar_rect))
        .chain(borders)
        .chain(nodes)
        .chain(labels)
        .chain(titles)
        .any(|other| overlaps(area, other))
}

/// `layers` — the layers of the plate of a title of a block of steps; none in a picture of another kind.
fn render_frame_title(frame: &FrameGeometry, types: &NodeTypes, background: bool, layers: Option<&str>) -> String {
    let title = &frame.title;
    // The title takes the colour of the frame line. A typed frame starts it with the type icon: the icon sits
    // inside the title group, so the frame link and the hover area cover both. The icon is centred on the
    // centre line of the text, not on the plate: the text sits low in its plate.
    let (text_class, mark, shift) = match frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
        Some(kind) => (
            format!("t-{kind}"),
            render_type_mark_sized(
                kind,
                types,
                title.x + text::FRAME_TITLE_INSET,
                title.y + text::FRAME_TITLE_MARK_TOP,
                text::FRAME_TITLE_MARK_SIZE,
            ),
            text::FRAME_TITLE_MARK_ADVANCE,
        ),
        None => ("t-frame".to_string(), String::new(), 0.0),
    };
    let group = format!(
        r#"<g data-frame-title="{}"{}>{}{}{mark}<text x="{}" y="{}" class="{text_class}" font-size="{}" font-weight="600">{}</text></g>"#,
        escape(&frame.id),
        has_link(frame.href.as_deref()),
        render_plate(title, background, layers.is_some()),
        layers.unwrap_or_default(),
        number(title.x + text::FRAME_TITLE_INSET + shift),
        number(title.y + text::FRAME_TITLE_BASELINE),
        number(title.size),
        escape(&frame.label)
    );
    wrap_in_link(frame.href.as_deref(), group)
}

/// The pointer finds a trunk within this width.
const TRUNK_HIT_WIDTH: f64 = 10.0;

/// Trunk of a node of a sequence: a line in the colour of the node's type, as strong as the model says, and over
/// it a wide line that is not seen and catches the pointer for the node. The steps that cross a trunk are drawn
/// above it and catch the pointer first. `plain` — the cursor of a node with a link stays plain on its trunk.
/// `dashed` — the picture draws activations: by the rule `auto` of the model its trunks are dashed lifelines.
fn render_trunk(trunk: &TrunkGeometry, tone: &str, look: &SequenceSettings, dashed: bool, plain: &str) -> String {
    let style = match look.trunk_line {
        TrunkLine::Auto if dashed => LineStyle::Dashed,
        TrunkLine::Auto | TrunkLine::Solid => LineStyle::Solid,
        TrunkLine::Dashed => LineStyle::Dashed,
        TrunkLine::Dotted => LineStyle::Dotted,
    };
    let opacity = if style == LineStyle::Solid { look.trunk_opacity } else { look.trunk_dashed_opacity };
    let width = match look.trunk_width_pixels == 1.0 {
        true => String::new(),
        false => format!(r#" stroke-width="{}""#, number(look.trunk_width_pixels)),
    };
    let line = format!("M {} {} L {} {}", number(trunk.from[0]), number(trunk.from[1]), number(trunk.to[0]), number(trunk.to[1]));
    format!(
        r#"<path data-trunk-of="{}" d="{line}" class="s-{tone}{}" stroke="currentcolor"{width} stroke-opacity="{}" fill="none" pointer-events="none"/><path d="{line}" stroke="transparent" stroke-width="{TRUNK_HIT_WIDTH}" fill="none" pointer-events="stroke"{plain}/>"#,
        escape(&trunk.node),
        style.class(),
        number(opacity)
    )
}

/// Activation of a node of a sequence: a bar on its trunk in the colours of the node, over a plate that keeps
/// the trunk from showing through. It lies in the group of its node, as the trunk does, and catches the pointer
/// for the node.
fn render_bar(bar: &BarGeometry, fill: &str, plain: &str) -> String {
    let shape = format!(
        r#"x="{}" y="{}" width="{}" height="{}" rx="1.5""#,
        number(bar.x),
        number(bar.y),
        number(bar.width),
        number(bar.height)
    );
    format!(
        r#"<rect {shape} class="c-mask" pointer-events="none"/><rect data-bar-of="{}" {shape} class="{fill}" stroke-width="1"{plain}/>"#,
        escape(&bar.node)
    )
}

fn bar_rect(bar: &BarGeometry) -> Rect {
    [bar.x, bar.y, bar.x + bar.width, bar.y + bar.height]
}

/// The colour class of the steps of a sequence that leave a node of the type `tone`; none — the colour of the
/// relations of every diagram, by the classes of the styles. The class sets `color`: lines and heads take it.
fn step_paint(look: &SequenceSettings, tone: &str) -> Option<String> {
    match look.step_color {
        StepColor::Neutral => None,
        StepColor::Source => Some(format!("s-{tone}")),
        StepColor::Text => Some(INK_CLASS.to_string()),
    }
}

/// The class of the colour of the primary text for a line; its rule is written into the pictures that use it.
const INK_CLASS: &str = "q-ink";
const INK_CSS: &str = "svg .q-ink { color: var(--text); }\n";

fn step_head_id(paint: Option<&str>) -> String {
    paint.map_or_else(|| "step-head".to_string(), |class| format!("step-head-{class}"))
}

/// The arrow heads of the steps of a sequence, one for each colour: sized in pixels, not by the width of the
/// line, with the point on the end of the line. The line itself stops under the head.
fn step_markers(paints: &[Option<String>], look: &SequenceSettings) -> String {
    let [length, height] = crate::sequence::arrow_head(look);
    let mut markers = String::new();
    for (index, paint) in paints.iter().enumerate() {
        if paints[..index].contains(paint) {
            continue;
        }
        let colors = match paint {
            Some(class) => format!(r#"class="{class}" fill="currentcolor""#),
            None => r#"class="m-default""#.to_string(),
        };
        let _ = write!(
            markers,
            "\n    <marker id=\"{}\" markerUnits=\"userSpaceOnUse\" markerWidth=\"{l}\" markerHeight=\"{h}\" refX=\"{STEP_HEAD_UNDER}\" refY=\"{}\" orient=\"auto\"><polygon points=\"0 0, {l} {}, 0 {h}\" {colors}/></marker>",
            step_head_id(paint.as_deref()),
            number(height / 2.0),
            number(height / 2.0),
            l = number(length),
            h = number(height),
        );
    }
    markers
}

/// The line of a step runs this far under the base of its head, so no seam shows between them.
const STEP_HEAD_UNDER: f64 = 1.0;

fn render_edge(edge: &EdgeGeometry, gaps: &[[f64; 2]], step: Option<(&SequenceSettings, Option<&str>)>) -> String {
    if let Some((look, paint)) = step {
        // A step of a sequence: its line stops at the base of its head, and the point of the head is the end.
        let mut points = edge.points.clone();
        let last = points.len() - 1;
        let (end, before) = (points[last], points[last - 1]);
        let piece = (end[0] - before[0]).hypot(end[1] - before[1]);
        let back = (crate::sequence::arrow_head(look)[0] - STEP_HEAD_UNDER).min(piece / 2.0);
        points[last] = [end[0] - (end[0] - before[0]) / piece * back, end[1] - (end[1] - before[1]) / piece * back];
        let colors = match paint {
            Some(class) => format!(r#"class="{class}{}" stroke="currentcolor" fill="none""#, edge.line.class()),
            None => format!(r#"class="a-default{}""#, edge.line.class()),
        };
        return format!(
            r#"<path {} d="{}" {colors} stroke-width="{}" marker-end="url(#{})"/>"#,
            edge_attributes(edge),
            rounded_path(&points),
            number(look.step_width_pixels),
            step_head_id(paint)
        );
    }
    let (line_class, marker, _) = arrow_classes(&edge.variant);
    // A line cut by crossing gaps keeps its whole path in data-flow-d: the hover animation runs along it as one line.
    let flow = if gaps.is_empty() {
        String::new()
    } else {
        format!(r#" data-flow-d="{}""#, rounded_path(&edge.points))
    };
    // The line stops under the base of its head, and the point of the head touches the border of the target.
    let mut points = edge.points.clone();
    let last = points.len() - 1;
    let (end, before) = (points[last], points[last - 1]);
    let piece = (end[0] - before[0]).hypot(end[1] - before[1]);
    if piece > 0.0 {
        let back = (ARROW_TIP_GAP + ARROW_HEAD_UNDER).min(piece / 2.0);
        points[last] = [end[0] - (end[0] - before[0]) / piece * back, end[1] - (end[1] - before[1]) / piece * back];
    }
    format!(
        r#"<path {}{flow} d="{}" class="{line_class}{}" stroke-width="1.5" marker-end="url(#{marker})"/>"#,
        edge_attributes(edge),
        path_with_gaps(&points, gaps),
        edge.line.class()
    )
}

/// The point of the head of a relation stands this far from the edge of its target: on the outer side of a border
/// of 1.5, touching it. The line runs under the head as far as `ARROW_HEAD_UNDER` from its point: the head is 5
/// units of the marker long at a line of 1.5, and the line keeps one unit under its base, so no seam shows.
const ARROW_TIP_GAP: f64 = 0.75;
const ARROW_HEAD_UNDER: f64 = 6.0;

/// The round of the signals of a sequence. The steps take their turns in their order: the dot of a step leaves
/// at the moment the dot of the step before arrives, and a step with a reply gets a second turn right after its
/// own, for the dot that rides back. A turn lasts the slot of the model, longer on a long step: a dot rides no
/// faster than the model lets it.
///
/// A new dot leaves the first step every interval of the model, so several dots are on their way at once, each
/// on a step of its own: the dots of a step leave one interval apart, the first of them when the first dot of
/// the picture reaches the step. An interval is longer than the longest stay of a dot on an arrow — its ride, and
/// the ride back of a reply —, so two dots never share an arrow: an interval that is not is raised to the next
/// multiple of the slot above that stay. A chain shorter than the interval starts anew after its last turn and
/// a pause, and so does every chain when the interval of the model is 0: one dot at a time.
/// For every step: when its dot leaves and how long it rides, seconds; and the period all the dots share.
pub(crate) fn signal_round(edges: &[EdgeGeometry], look: &SequenceSettings) -> (Vec<[f64; 2]>, f64) {
    let hundredths = |seconds: f64| (seconds * 100.0).round() / 100.0;
    let mut clock = 0.0;
    let mut turns = Vec::with_capacity(edges.len());
    for edge in edges {
        let slot = hundredths(look.signal_slot_seconds.max(signal_length(&edge.points) / look.signal_fastest_pixels_per_second));
        turns.push([clock, slot]);
        clock = hundredths(clock + slot * if edge.reply.is_some() { 2.0 } else { 1.0 });
    }
    let chain = hundredths(clock + look.signal_round_pause_seconds);
    let (interval, slot) = (look.signal_interval_seconds, look.signal_slot_seconds);
    if interval <= 0.0 {
        return (turns, chain);
    }
    let stay = |(turn, edge): (&[f64; 2], &EdgeGeometry)| turn[1] * if edge.reply.is_some() { 2.0 } else { 1.0 };
    let longest = turns.iter().zip(edges).map(stay).fold(0.0, f64::max);
    let interval = if longest < interval { interval } else { ((longest / slot).floor() + 1.0) * slot };
    (turns, hundredths(interval.min(chain)))
}

/// The signals of one step of a round: one dot from the source in its turn and, for a step with a reply, one
/// dot back in the turn after. Every dot is a group on the clock of the round; a step with a list of words has
/// a group for each word, and they take the rounds one after another. `waves` — a new dot leaves the first step
/// every period: a dot of a step far down the chain first leaves when the first dot of the picture reaches it.
fn render_round_signal(edge: &EdgeGeometry, tones: [&str; 2], turn: [f64; 2], period: f64, waves: bool) -> [String; 2] {
    let [start, slot] = turn;
    let length = signal_length(&edge.points);
    let path = rounded_path(&edge.points);
    let points = SignalLine { points: &edge.points, hook: edge.from == edge.to };
    // One unit of the path is what a dot would ride in a period: the ride takes the slot.
    let spacing = length * period / slot;
    let phase = |start: f64| if waves { -start / period } else { 1.0 - start / period };
    let forward = edge.signal.as_ref().map_or(&[][..], SignalWords::words);
    let [mut dots, mut words] = signal_dots(&path, points, length, tones[0], forward, false, phase(start), spacing, period, true);
    if let Some(reply) = &edge.reply {
        let [back_dots, back_words] = signal_dots(&path, points, length, tones[1], reply.words(), true, phase(start + slot), spacing, period, true);
        dots += &back_dots;
        words += &back_words;
    }
    [dots, words]
}

/// Signals of one relation: dots from the source and, for a relation with a reply, dots back from the target.
/// `tones` — the colour classes of the source and of the target; `rhythm` — the distance between two dots of the
/// relation and its phase, a share of the period, that keeps the relations from starting together.
/// The dots of the relation, and apart from them the words of the dots: the words are drawn in a layer above the
/// relation labels, so the plate of a label does not hide a word that passes it.
fn render_signal(edge: &EdgeGeometry, tones: [&str; 2], rhythm: SignalRhythm, settings: &RenderSettings) -> [String; 2] {
    let SignalRhythm { spacing, phase } = rhythm;
    let length = signal_length(&edge.points);
    let period = spacing / settings.signal_speed_pixels_per_second;
    let path = rounded_path(&edge.points);
    let forward = edge.signal.as_ref().map_or(&[][..], SignalWords::words);
    // A relation of a node to itself is the hook of a sequence.
    let points = SignalLine { points: &edge.points, hook: edge.from == edge.to };
    let [mut dots, mut words] = signal_dots(&path, points, length, tones[0], forward, false, phase, spacing, period, false);
    if let Some(reply) = &edge.reply {
        // Half a period apart from the forward dots: the two streams do not leave the ends together.
        let phase = (phase + 0.5).fract();
        let [back_dots, back_words] = signal_dots(&path, points, length, tones[1], reply.words(), true, phase, spacing, period, false);
        dots += &back_dots;
        words += &back_words;
    }
    [dots, words]
}

/// Length of a line along its pieces, in pixels.
fn signal_length(points: &[[f64; 2]]) -> f64 {
    points
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).abs() + (pair[1][1] - pair[0][1]).abs())
        .sum()
}

/// Rhythm of the dots of one relation: the distance between two of them, in pixels, and the phase, a share of
/// the period.
#[derive(Clone, Copy)]
struct SignalRhythm {
    spacing: f64,
    phase: f64,
}

/// Rhythm of the dots of every relation. The speed is one for the picture; the spacing is the relation's own.
///   * A line shorter than the spacing would stand empty most of the time: its dots leave closer, so that the
///     line is empty for no longer than a dot needs to cross the pause.
///   * Relations that leave one point, or enter one, share a trunk, and the trunk carries the dots of them all:
///     the dots of such a bundle leave more rarely, the more of them the more rarely, with one spacing for the
///     bundle. They take the phase of the first of them and split the period evenly — measured from the shared
///     point — so their dots and words do not ride the trunk on top of each other.
///   * Golden-ratio steps spread the phases of the bundles evenly whatever the number of relations.
fn signal_rhythms(edges: &[EdgeGeometry], settings: &RenderSettings) -> Vec<SignalRhythm> {
    let sharing = |index: usize, end: fn(&EdgeGeometry) -> Option<&[f64; 2]>| -> Vec<usize> {
        (0..edges.len()).filter(|&other| end(&edges[other]) == end(&edges[index])).collect()
    };
    (0..edges.len())
        .map(|index| {
            let leaving = sharing(index, |edge| edge.points.first());
            let entering = sharing(index, |edge| edge.points.last());
            let converges = entering.len() > leaving.len();
            let bundle = if converges { entering } else { leaving };
            let longest = bundle.iter().map(|&other| signal_length(&edges[other].points)).fold(0.0, f64::max);
            let thinning = 1.0 + (bundle.len() - 1) as f64 * settings.signal_fan_thinning;
            let spacing = settings.signal_spacing_pixels.min(longest + settings.signal_pause_pixels) * thinning;
            let place = bundle.iter().position(|&other| other == index).unwrap_or(0);
            // A bundle that converges meets at the end of its lines: the phase counts from there.
            let reach = if converges { signal_length(&edges[index].points) / spacing } else { 0.0 };
            let phase = (bundle[0] as f64 * 0.618_034 + place as f64 / bundle.len() as f64 + reach).fract();
            SignalRhythm { spacing, phase }
        })
        .collect()
}

/// The line as a dot rides it: the length of the rounded path and, for every bend, the distance from the start to
/// its middle. A rounded corner is shorter than the corner of the polyline.
fn signal_track(points: &[[f64; 2]]) -> (f64, Vec<f64>) {
    let piece = |index: usize| (points[index][0] - points[index - 1][0]).hypot(points[index][1] - points[index - 1][1]);
    let (mut length, mut cut, mut bends) = (0.0, 0.0, Vec::new());
    for index in 1..points.len() {
        let last = index + 1 == points.len();
        let extent = if last { 0.0 } else { (CORNER_RADIUS * SMOOTH_EXTENT).min(piece(index) / 2.0).min(piece(index + 1) / 2.0) };
        let extent = if extent < 1.0 { 0.0 } else { extent };
        length += piece(index) - cut - extent;
        if !last {
            let turns = (points[index - 1][1] == points[index][1]) != (points[index][1] == points[index + 1][1]);
            let curve = extent * if turns { SMOOTH_CORNER_LENGTH } else { 2.0 };
            bends.push(length + curve / 2.0);
            length += curve;
        }
        cut = extent;
    }
    (length, bends)
}

/// Place of a word relative to its dot.
enum WordPlace {
    /// A line without a bend: one place.
    Still([f64; 2]),
    /// A line with bends: the `values` and `keyTimes` of a shift of the word within the period of its group.
    Moving(String, String),
}

/// The line of a relation for its signals. `hook` — the line leaves a trunk and comes back to it, with its label
/// to the right of it.
#[derive(Clone, Copy)]
struct SignalLine<'a> {
    points: &'a [[f64; 2]],
    hook: bool,
}

/// Where the word of a dot stands on each piece of the line and when it moves from one place to the next.
/// `ride` — the share of the period the dot is on the line; a dot of a reply rides the line backwards.
/// On a hook the word keeps off the label beside it, whichever way the dot rides: above the upper arm, inside
/// the hook on its upright piece, under the lower arm.
/// `round` — the round of a sequence: one dot is on its way at a time, so the word of a reply rides under the
/// line as the word of a signal does, and the label above the line stays at its arrow.
fn signal_word_places(line: SignalLine, word: &str, back: bool, ride: f64, round: bool) -> WordPlace {
    let points = line.points;
    let aside = SIGNAL_WORD_ASIDE + text::text_width(word, SIGNAL_WORD_FONT) / 2.0;
    let place = |index: usize| match (points[index][1] == points[index + 1][1], back) {
        (true, _) if line.hook => [0.0, if index == 0 { SIGNAL_WORD_ABOVE } else { SIGNAL_WORD_BELOW }],
        (false, _) if line.hook => [-aside, SIGNAL_WORD_LEVEL],
        (true, false) => [0.0, SIGNAL_WORD_BELOW],
        (true, true) if round => [0.0, SIGNAL_WORD_BELOW],
        (true, true) => [0.0, SIGNAL_WORD_ABOVE],
        (false, false) => [aside, SIGNAL_WORD_LEVEL],
        (false, true) => [-aside, SIGNAL_WORD_LEVEL],
    };
    let (length, bends) = signal_track(points);
    if bends.is_empty() {
        return WordPlace::Still(place(0));
    }
    // Each bend: the place before it until the window opens, the place after it from the moment the window closes.
    // A window reaches no further than half the way to the neighbouring bend or to the end of the line.
    let mut keys: Vec<(f64, [f64; 2])> = Vec::new();
    for (index, &middle) in bends.iter().enumerate() {
        let before = if index == 0 { 0.0 } else { bends[index - 1] };
        let after = bends.get(index + 1).copied().unwrap_or(length);
        keys.push((middle - SIGNAL_WORD_TURN.min((middle - before) / 2.0), place(index)));
        keys.push((middle + SIGNAL_WORD_TURN.min((after - middle) / 2.0), place(index + 1)));
    }
    if back {
        keys.reverse();
    }
    let moment = |distance: f64| ride * if back { 1.0 - distance / length } else { distance / length };
    let first = keys[0].1;
    let last = keys[keys.len() - 1].1;
    let pair = |place: [f64; 2]| format!("{},{}", number(place[0]), number(place[1]));
    let values = std::iter::once(first).chain(keys.iter().map(|key| key.1)).chain([last]).map(pair);
    let times = std::iter::once(0.0).chain(keys.iter().map(|key| moment(key.0))).chain([1.0]).map(share);
    WordPlace::Moving(values.collect::<Vec<_>>().join(";"), times.collect::<Vec<_>>().join(";"))
}

/// Dots of one direction. One unit of the path is the distance between two dots — `spacing` — and `period` is the
/// time a dot needs to cross it, so the dots of every relation have one speed.
///   * Without a word: the whole path twice, a dash of no length with a round cap and the glow under it, moved by
///     the style animation with the period of the relation.
///   * With a word: the dot and its word are two groups that ride the path on one clock, so the word cannot drift
///     from its dot; the word is returned apart, for the layer above the labels.
///     As many groups as dots fit on the path, and no fewer than there are variants of the word; each rides once
///     and waits unseen for the rest of its period, so a dot leaves every spacing and each carries its own word.
///   * `round` — the dots of a round of a sequence: always groups, with or without a word, one for each variant
///     of the word and one at least. A negative `phase` — the groups do not run yet when the picture opens: the
///     first one starts that share of the period later, the next ones a period apart.
#[allow(clippy::too_many_arguments)]
fn signal_dots(
    path: &str,
    points: SignalLine,
    length: f64,
    tone: &str,
    words: &[String],
    back: bool,
    phase: f64,
    spacing: f64,
    period: f64,
    round: bool,
) -> [String; 2] {
    let units = length / spacing;
    let worded = words.iter().any(|word| !word.is_empty());
    let silent = [String::new()];
    let words = if round && !worded { &silent[..] } else { words };
    if !worded && !round {
        let attributes = format!(
            r#"d="{path}" pathLength="{}" style="animation-delay: -{}s""#,
            number(units),
            number(phase * period)
        );
        let class = if back { "signal signal-back" } else { "signal" };
        return [
            format!(
                r#"<g class="{tone}" style="--signal-period: {}s"><path class="{class} signal-glow" {attributes}/><path class="{class}" {attributes}/></g>"#,
                number(period)
            ),
            String::new(),
        ];
    }
    let count = if round { words.len() as f64 } else { units.ceil().max(words.len() as f64) };
    // Shares of the group's period: the ride, and the fade of the word at each end of it.
    let ride = units / count;
    let fade = ride * (SIGNAL_WORD_FADE / length).min(0.5);
    let key_points = if back { "1;0;0" } else { "0;1;1" };
    deal_words(words, count as usize, path, back)
        .into_iter()
        .enumerate()
        .map(|(index, word)| {
            // The place beside the dot depends on the width of the word.
            let places = signal_word_places(points, word, back, ride, round);
            let begin = match phase < 0.0 {
                true => number((index as f64 - phase) * period),
                false => format!("-{}", number((phase + index as f64) * period)),
            };
            let timing = format!(r#"dur="{}s" begin="{begin}s" repeatCount="indefinite""#, number(count * period));
            let silent = round && word.is_empty();
            let word = match &places {
                WordPlace::Still([x, y]) => format!(r#"<text x="{}" y="{}">{}</text>"#, number(*x), number(*y), escape(word)),
                WordPlace::Moving(values, times) => format!(
                    r#"<text>{}<animateTransform attributeName="transform" type="translate" {timing} values="{values}" keyTimes="{times}"/></text>"#,
                    escape(word)
                ),
            };
            // The same ride for the dot and for its word: one clock, two layers.
            let riding = format!(
                r#"<animateMotion {timing} calcMode="linear" keyPoints="{key_points}" keyTimes="0;{ride};1" path="{path}"/><animate attributeName="opacity" {timing} values="0;1;1;0;0" keyTimes="0;{};{};{ride};1"/>"#,
                share(fade),
                share(ride - fade),
                ride = share(ride)
            );
            [
                // The one dot of a round is larger than a dot of a stream: the eye follows it alone.
                match round {
                    true => format!(r#"<g class="signal-word {tone}" opacity="0"><circle r="6.5" class="signal-glow"/><circle r="2.2"/>{riding}</g>"#),
                    false => format!(r#"<g class="signal-word {tone}" opacity="0"><circle r="4.5" class="signal-glow"/><circle r="1.5"/>{riding}</g>"#),
                },
                if silent { String::new() } else { format!(r#"<g class="signal-word {tone}" opacity="0">{word}{riding}</g>"#) },
            ]
        })
        .fold([String::new(), String::new()], |[dots, words], [dot, word]| [dots + &dot, words + &word])
}

/// The words of the groups of one direction, in the order of the groups: shuffled rounds of the variants, so the
/// boxes seem to send them at random, and the same layout always gives the same picture — the seed is the line
/// itself. A round does not start with the word the round before ended with.
fn deal_words<'a>(words: &'a [String], count: usize, path: &str, back: bool) -> Vec<&'a str> {
    let variants: Vec<&str> = words.iter().map(String::as_str).collect();
    let seed = path
        .bytes()
        .fold(2_166_136_261 ^ back as u32, |hash, byte| (hash ^ byte as u32).wrapping_mul(16_777_619));
    let mut random = Random::new(seed);
    let mut dealt: Vec<&str> = Vec::with_capacity(count + variants.len());
    while dealt.len() < count {
        let mut round = random.shuffled(&variants);
        if round.len() > 1 && dealt.last() == round.first() {
            round.swap(0, 1);
        }
        dealt.extend(round);
    }
    dealt.truncate(count);
    // The groups go round: the last one is followed by the first.
    if count > 2 && dealt[count - 1] == dealt[0] {
        let fits = |word: &&str| *word != dealt[0] && *word != dealt[count - 2];
        if let Some(other) = variants.iter().copied().find(fits) {
            dealt[count - 1] = other;
        }
    }
    dealt
}

/// The word of a dot stands right beside it, never on a diagonal: under the dot, centred, where the line runs across,
/// and to the right of the dot, level with it, where the line runs down. The word of a reply mirrors that — above
/// the dot and to the left of it — so two words that pass each other on one line do not meet. Pixels from the dot
/// centre: to the near end of the word, to its baseline above and below the dot, and to the baseline that puts the
/// middle of the letters level with the dot.
/// Font of the word as the styles set it: the width of the word comes from it.
const SIGNAL_WORD_FONT: f64 = 7.0;
const SIGNAL_WORD_ASIDE: f64 = 7.0;
const SIGNAL_WORD_ABOVE: f64 = -7.0;
const SIGNAL_WORD_BELOW: f64 = 11.5;
const SIGNAL_WORD_LEVEL: f64 = 2.2;
/// At a bend the word moves from one place to the other while the dot goes this far to the middle of the bend and
/// as far after it.
const SIGNAL_WORD_TURN: f64 = 10.0;
/// Length of the curve of a rounded right corner, in its extents along one side.
const SMOOTH_CORNER_LENGTH: f64 = 1.69;
/// Stretch of the path over which a dot with a word appears and disappears, in pixels.
const SIGNAL_WORD_FADE: f64 = 16.0;

/// A share of a period for `keyTimes`: four decimals, so that a long path keeps its timing.
fn share(value: f64) -> String {
    format!("{}", (value.clamp(0.0, 1.0) * 10000.0).round() / 10000.0)
}

/// Half a gap where a line passes under another one, in pixels.
const CROSSING_GAP: f64 = 4.0;

/// Crossing points where each relation is cut: two lines cross at right angles inside straight pieces of both,
/// away from their bends. The secondary line of a main/secondary pair gets the gap; of two equal lines — the
/// horizontal one.
fn crossing_gaps(edges: &[EdgeGeometry]) -> Vec<Vec<[f64; 2]>> {
    let margin = CROSSING_GAP + 1.0;
    let pieces = |edge: &EdgeGeometry| -> Vec<([f64; 2], [f64; 2])> {
        edge.points.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let inside = |value: f64, a: f64, b: f64| value > a.min(b) + margin && value < a.max(b) - margin;
    let mut gaps = vec![Vec::new(); edges.len()];
    for first in 0..edges.len() {
        for second in first + 1..edges.len() {
            for (a0, a1) in pieces(&edges[first]) {
                for (b0, b1) in pieces(&edges[second]) {
                    let a_horizontal = a0[1] == a1[1];
                    let b_horizontal = b0[1] == b1[1];
                    if a_horizontal == b_horizontal {
                        continue;
                    }
                    let (horizontal, vertical) = if a_horizontal { ((a0, a1), (b0, b1)) } else { ((b0, b1), (a0, a1)) };
                    let point = [vertical.0[0], horizontal.0[1]];
                    if !inside(point[0], horizontal.0[0], horizontal.1[0])
                        || !inside(point[1], vertical.0[1], vertical.1[1])
                    {
                        continue;
                    }
                    let cut = match (edges[first].primary, edges[second].primary) {
                        (true, false) => second,
                        (false, true) => first,
                        _ if a_horizontal => first,
                        _ => second,
                    };
                    gaps[cut].push(point);
                }
            }
        }
    }
    gaps
}

/// Rounded path cut at the gap points: each gap leaves CROSSING_GAP pixels free on both sides of the point.
fn path_with_gaps(points: &[[f64; 2]], gaps: &[[f64; 2]]) -> String {
    if gaps.is_empty() {
        return rounded_path(points);
    }
    let mut parts: Vec<Vec<[f64; 2]>> = vec![vec![points[0]]];
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let length = (end[0] - start[0]).hypot(end[1] - start[1]);
        let mut cuts: Vec<f64> = gaps
            .iter()
            .filter(|gap| {
                let on_line = if start[1] == end[1] { gap[1] == start[1] } else { gap[0] == start[0] };
                let along = (gap[0] - start[0]).hypot(gap[1] - start[1]);
                on_line && along > 0.0 && along < length
                    && (gap[0] - start[0]) * (end[0] - start[0]) + (gap[1] - start[1]) * (end[1] - start[1]) > 0.0
            })
            .map(|gap| (gap[0] - start[0]).hypot(gap[1] - start[1]))
            .collect();
        cuts.sort_by(f64::total_cmp);
        // Several lines crossing at one point (a shared trunk) or close crossings give one merged gap.
        cuts.dedup_by(|next, previous| *next - *previous < 2.0 * CROSSING_GAP);
        let at = |distance: f64| {
            [
                start[0] + (end[0] - start[0]) / length * distance,
                start[1] + (end[1] - start[1]) / length * distance,
            ]
        };
        for cut in cuts {
            parts.last_mut().expect("a part is open").push(at(cut - CROSSING_GAP));
            parts.push(vec![at(cut + CROSSING_GAP)]);
        }
        parts.last_mut().expect("a part is open").push(end);
    }
    parts
        .iter()
        .filter(|part| part.len() >= 2)
        .map(|part| rounded_path(part))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `layers` — the layers of the plate of a label of a sequence, inside blocks of steps; none in a picture of
/// another kind.
fn render_edge_label(edge: &EdgeGeometry, background: bool, layers: Option<String>, tone: &str, paint: Option<&str>) -> Option<String> {
    let label = edge.label.as_ref()?;
    let (_, _, text_class) = arrow_classes(&edge.variant);
    let text_box = &label.text_box;
    let center_x = number(text_box.x + text_box.width / 2.0);
    let lines: Vec<&str> = label.text.lines().collect();
    // The first line of a label with a step badge is drawn in two parts: the digits on their plate and the rest
    // after it, centred together. The dot of the number is not drawn.
    let badge = label
        .step_badge
        .then(|| lines.first().and_then(|line| text::split_step(line)))
        .flatten();
    let top = text_box.y;
    let baseline = |index: usize| top + text::EDGE_LABEL_BASELINE + index as f64 * text::EDGE_LABEL_LINE_STEP;
    let mut parts = vec![render_plate(text_box, background, layers.is_some()), layers.unwrap_or_default()];
    for (index, line) in lines.iter().enumerate() {
        if let (0, Some((step, rest))) = (index, badge) {
            let plate = text::step_plate_width(step);
            let left = text_box.x + (text_box.width - text::step_line_width(step, rest, text_box.size)) / 2.0;
            // The number in reverse: a plate of the label text colour, digits of the canvas colour. The digits have no descender, so the plate is
            // centred on the middle of their height, not on the text line.
            let middle = baseline(0) - text::STEP_BADGE_RAISE_EM * text::STEP_BADGE_FONT;
            parts.push(format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" class="step-plate"/><text x="{}" y="{}" class="step-number" font-size="{}" font-weight="700" text-anchor="middle">{}</text>"#,
                number(left),
                number(middle - text::STEP_PLATE_HEIGHT / 2.0),
                number(plate),
                number(text::STEP_PLATE_HEIGHT),
                number(text::STEP_PLATE_CORNER),
                number(left + plate / 2.0),
                number(baseline(0)),
                number(text::STEP_BADGE_FONT),
                escape(step)
            ));
            if !rest.is_empty() {
                parts.push(format!(
                    r#"<text x="{}" y="{}" class="{text_class}" font-size="{}">{}</text>"#,
                    number(left + plate + text::STEP_BADGE_TEXT_GAP),
                    number(baseline(0)),
                    number(text_box.size),
                    escape(rest)
                ));
            }
            continue;
        }
        parts.push(format!(
            r#"<text x="{center_x}" y="{}" class="{text_class}" font-size="{}" text-anchor="middle">{}</text>"#,
            number(baseline(index)),
            number(text_box.size),
            escape(line)
        ));
    }
    // Technology goes on the bottom line, as in a node, in its own colour.
    if let Some(technology) = &label.technology {
        parts.push(format!(
            r#"<text x="{center_x}" y="{}" class="t-edge-technology" font-size="{}" text-anchor="middle">{}</text>"#,
            number(
                top + lines.len() as f64 * text::EDGE_LABEL_LINE_STEP + text::EDGE_TECHNOLOGY_LINE_STEP
            ),
            number(text::EDGE_TECHNOLOGY_FONT),
            escape(technology)
        ));
    }
    parts.extend(hint_sign(edge, tone, paint));
    let group = format!("<g {}>{}</g>", edge_attributes(edge), parts.join(""));
    Some(wrap_in_link(edge.href.as_deref(), group))
}

/// Mark of a hint: a short bar on the line of the relation, lying along it, in the colour of the line, where
/// the leader of the hint starts. It holds still. While the hint is open the bar keeps its outline alone: its
/// inside takes the canvas colour and shows a core in the colour of the hint, from which the leader goes.
/// It belongs to the label group, so it is dimmed and highlighted with its relation.
/// `paint` — the colour class of the line of a step of a sequence that is not drawn in the colour of relations.
fn hint_sign(edge: &EdgeGeometry, tone: &str, paint: Option<&str>) -> Option<String> {
    let hint = edge.hint.as_ref()?;
    let ([x, y], [width, height]) = hint_mark(edge, hint);
    let (line_class, _, _) = arrow_classes(&edge.variant);
    let fill_class = line_class.replacen("a-", "m-", 1);
    let sign_paint = match paint {
        Some(class) => format!(r#"{class}" stroke="currentcolor" fill="currentcolor"#),
        None => format!("{line_class} {fill_class}"),
    };
    let rect = |width: f64, height: f64, corner: f64| {
        format!(
            r#"x="{}" y="{}" width="{}" height="{}" rx="{}""#,
            number(x - width / 2.0),
            number(y - height / 2.0),
            number(width),
            number(height),
            number(corner)
        )
    };
    // The outline is a part of the shape: the rectangle is drawn smaller by its stroke.
    let shape = rect(width - 1.0, height - 1.0, HINT_MARK_CORNER);
    let [long, short] = HINT_MARK_CORE;
    let core = if height > width { rect(short, long, short / 2.0) } else { rect(long, short, short / 2.0) };
    Some(format!(r#"<rect {shape} class="hint-sign {sign_paint}"/><rect {core} class="hint-core s-{tone}"/>"#))
}

/// Centre and size of the mark of a hint: a bar that lies along the piece of the line it stands on.
fn hint_mark(edge: &EdgeGeometry, hint: &crate::files::HintGeometry) -> ([f64; 2], [f64; 2]) {
    let [x, y] = hint.leader.first().copied().unwrap_or_else(|| crate::hints::middle(&edge.points));
    let upright = edge.points.windows(2).any(|pair| {
        (pair[0][0] - pair[1][0]).abs() < 0.5 && (x - pair[0][0]).abs() < 0.5 && y >= pair[0][1].min(pair[1][1]) && y <= pair[0][1].max(pair[1][1])
    });
    let [long, short] = text::HINT_MARK_BAR;
    ([x, y], if upright { [short, long] } else { [long, short] })
}

/// Corner of the mark: a bar with its corners rounded a little, not a pill. The core of an open mark: its
/// length and its width.
const HINT_MARK_CORNER: f64 = 1.2;
const HINT_MARK_CORE: [f64; 2] = [4.0, 2.0];

/// A relation with a hint and without a label carries the mark alone.
fn render_lone_hint_sign(edge: &EdgeGeometry, tone: &str, paint: Option<&str>) -> Option<String> {
    Some(format!("<g {}>{}</g>", edge_attributes(edge), hint_sign(edge, tone, paint)?))
}

/// Hint of a relation, a callout and not one more box of the diagram: left-aligned lines on a soft backing
/// without an outline, a thin rule — a shelf along the top of the text or a bar along its left, whichever the
/// leader comes to — and the leader from the mark on the line of the relation. Marked words, the rule and the
/// leader take the colour of the source node's type. Hidden until the script shows it for the relation under
/// the pointer; the styles grow it out of its mark.
fn render_hint(edge: &EdgeGeometry, tone: &str, font: f64) -> Option<String> {
    let hint = edge.hint.as_ref()?;
    let (x0, y0) = (hint.x, hint.y);
    let inset = text::HINT_INSET;
    let (left, top, right, bottom) = (x0 + inset, y0 + inset, x0 + hint.width - inset, y0 + hint.height - inset);
    let mut parts = Vec::new();
    if hint.leader.len() > 1 {
        // The leader starts at the core in the middle of its mark and is drawn over the outline of the mark.
        let way: Vec<String> = hint.leader.iter().map(|point| format!("{} {}", number(point[0]), number(point[1]))).collect();
        parts.push(format!(r#"<path d="M {}" class="hint-leader"/>"#, way.join(" L ")));
    }
    parts.push(format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" class="hint-back"/>"#,
        number(x0),
        number(y0),
        number(hint.width),
        number(hint.height)
    ));
    let (rule, end) = match hint.rule {
        HintRule::Top => ("top", [right, top]),
        HintRule::Left => ("left", [left, bottom]),
    };
    parts.push(format!(
        r#"<path d="M {} {} L {} {}" class="hint-rule"/>"#,
        number(left),
        number(top),
        number(end[0]),
        number(end[1])
    ));
    let left = number(x0 + text::HINT_PADDING);
    let mut baseline = y0 + text::HINT_PADDING + text::HINT_ASCENT - text::HINT_LINE_STEP;
    for line in &hint.lines {
        if line.is_empty() {
            baseline += text::HINT_PARAGRAPH_GAP;
            continue;
        }
        baseline += text::HINT_LINE_STEP;
        let pieces: String = line
            .iter()
            .map(|span| match span.mark {
                true => format!(r#"<tspan class="hint-mark">{}</tspan>"#, escape(&span.text)),
                false => escape(&span.text),
            })
            .collect();
        parts.push(format!(r#"<text x="{left}" y="{}">{pieces}</text>"#, number(baseline)));
    }
    // The whole block grows from its mark.
    let origin = hint.leader.first().copied().unwrap_or([x0 + inset, y0 + inset]);
    Some(format!(
        r#"<g class="hint s-{tone}" data-hint-edge="{}" data-hint-level="{}" data-hint-rule="{rule}" font-size="{}" style="transform-origin:{}px {}px">{}</g>"#,
        escape(&edge.id),
        hint.level,
        number(font),
        number(origin[0]),
        number(origin[1]),
        parts.join("")
    ))
}

/// Relation hover rail: a wide invisible line over the relation; for a relation with a link, a link.
fn render_hover_rail(edge: &EdgeGeometry) -> String {
    let rail = format!(
        r#"<path class="relationship-hit-rail" data-hit-edge="{}"{} d="{}"/>"#,
        escape(&edge.id),
        has_link(edge.href.as_deref()),
        rounded_path(&edge.points)
    );
    wrap_in_link(edge.href.as_deref(), rail)
}

fn render_legend(legend: &LegendGeometry, types: &NodeTypes) -> String {
    let items: Vec<String> = legend
        .items
        .iter()
        .map(|item| {
            format!(
                r#"<g data-legend-semantic-kind="{}"><rect x="{}" y="{}" width="{}" height="{}" rx="2.5" class="{}" stroke-width="1"/><text x="{}" y="{}" class="t-muted" font-size="{}" font-weight="500">{}</text></g>"#,
                escape(&item.node_type),
                number(item.x),
                number(item.baseline - 9.0),
                number(text::LEGEND_SWATCH_WIDTH),
                number(text::LEGEND_SWATCH_HEIGHT),
                fill_class(&item.node_type, types),
                number(item.x + text::LEGEND_SWATCH_WIDTH + text::LEGEND_SWATCH_GAP),
                number(item.baseline),
                number(text::LEGEND_ITEM_FONT),
                escape(&item.label)
            )
        })
        .collect();
    format!(
        "<g data-legend=\"\">\n    <text x=\"{}\" y=\"{}\" class=\"t-primary\" font-size=\"{}\" font-weight=\"650\">{}</text>\n    {}\n  </g>",
        number(legend.x),
        number(legend.title_y),
        number(text::LEGEND_TITLE_FONT),
        escape(&legend.title),
        items.join("\n    ")
    )
}

fn arrow_markers() -> String {
    ["default", "emphasis", "security"]
        .iter()
        .map(|variant| {
            let id = if *variant == "default" { "arrowhead".to_string() } else { format!("arrowhead-{variant}") };
            format!(r#"<marker id="{id}" markerWidth="5" markerHeight="7" refX="1" refY="3.5" orient="auto"><polygon points="0 0, 5 3.5, 0 7" class="m-{variant}"/></marker>"#)
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

/// The smallest node the region of the shadow filter is sized for: a node of a sequence at its narrowest. A Gantt
/// chart sizes it for its smallest node.
const SHADOW_REGION_NODE: [f64; 2] = [144.0, 72.0];

/// The shadow under a node, with `style.shadow` on: `layers` of its silhouette blurred and moved, each
/// `[opacity, blur, right, down]`, merged in their order, the colour from the styles. The silhouette alone casts
/// it, an element of its own first in the node, and is not drawn itself: a filter over the node would pale its
/// fill — WebKit blends what a filter holds in linear light. The region is the bounding box of the silhouette
/// with room for three blurs and the offset of every layer on the `smallest` node, rounded out to whole percents:
/// a region of the whole canvas makes WebKit stop drawing a large picture (see `glow_filters`).
fn shadow_filter(layers: &[[f64; 4]], smallest: [f64; 2]) -> String {
    let reach = |side: fn(f64, f64, f64) -> f64| layers.iter().map(|&[_, blur, right, down]| side(3.0 * blur, right, down)).fold(0.0, f64::max);
    let (left, right) = (reach(|blur, right, _| blur - right), reach(|blur, right, _| blur + right));
    let (top, bottom) = (reach(|blur, _, down| blur - down), reach(|blur, _, down| blur + down));
    let [width, height] = smallest;
    let share = |pixels: f64, of: f64| (pixels / of * 100.0).ceil();
    let cast: String = layers
        .iter()
        .enumerate()
        .map(|(index, &[opacity, blur, right, down])| {
            format!(
                r#"<feGaussianBlur in="SourceAlpha" stdDeviation="{}"/><feOffset dx="{}" dy="{}" result="cast{index}"/><feFlood class="node-shadow-paint" flood-opacity="{}"/><feComposite in2="cast{index}" operator="in" result="layer{index}"/>"#,
                number(blur),
                number(right),
                number(down),
                number(opacity)
            )
        })
        .collect();
    let merge: String = (0..layers.len()).map(|index| format!(r#"<feMergeNode in="layer{index}"/>"#)).collect();
    format!(
        r#"<filter id="node-shadow" filterUnits="objectBoundingBox" x="-{}%" y="-{}%" width="{}%" height="{}%" color-interpolation-filters="sRGB">{cast}<feMerge>{merge}</feMerge></filter>"#,
        share(left, width),
        share(top, height),
        100.0 + share(left, width) + share(right, width),
        100.0 + share(top, height) + share(bottom, height)
    )
}

/// The silhouette of a node: the boxes that together cover all it draws — the face with its tile, or the face and
/// the cards of its stack.
fn silhouette(node: &NodeGeometry, volume: Body) -> Vec<Rect> {
    let face = [node.x, node.y, node.x + node.width, node.y + node.height];
    let moved = |[left, top, right, bottom]: Rect, [aside, down]: [f64; 2]| [left + aside, top + down, right + aside, bottom + down];
    match volume {
        Body::Flat => vec![face],
        Body::Tile(depth) => vec![[face[0], face[1], face[2], face[3] + depth]],
        Body::Stack(step) => vec![face, moved(face, [step, step]), moved(face, [2.0 * step, 2.0 * step])],
    }
}

/// The element that casts the shadow of a node: its silhouette, a box with the corner radius of the node. Under
/// the blur a rounded box cannot be told from the smooth corner of the outline, and it is a third as long. A
/// silhouette of several boxes is one group: the filter blurs their union, where they overlap the shadow is not
/// darker.
fn render_shadow(node: &NodeGeometry, volume: Body) -> String {
    let boxes = silhouette(node, volume);
    let rect = |&[left, top, right, bottom]: &Rect, class: &str| {
        format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}"{class}/>"#,
            number(left),
            number(top),
            number(right - left),
            number(bottom - top),
            number(NODE_CORNER_RADIUS)
        )
    };
    match boxes.as_slice() {
        [single] => rect(single, r#" class="node-shadow""#),
        _ => format!(r#"<g class="node-shadow">{}</g>"#, boxes.iter().map(|one| rect(one, "")).collect::<String>()),
    }
}

/// Highlight glow via SVG filters: Safari does not draw CSS drop-shadow on elements inside SVG.
/// Name is glow-<colour>-<radius>, radius as in Archify's drop-shadow, blur is half the radius.
/// The filter region is the element's bounding box with margins for the blur: a node, a frame title, a relation
/// label. A region of the whole canvas is not used: WebKit stops drawing an element whose filter region is above
/// about 16 million device pixels — a diagram opened on the whole of a large window. A line cannot take these
/// filters — a straight relation has a zero-height bounding box; `hover.js` gives a line a filter of its own.
fn glow_filters() -> String {
    [("frontend", 3), ("frontend", 7), ("frontend", 10), ("database", 3), ("database", 7), ("emphasis", 5)]
        .iter()
        .map(|(color, radius)| {
            let deviation = number(*radius as f64 / 2.0);
            format!(
                r#"<filter id="glow-{color}-{radius}" filterUnits="objectBoundingBox" x="-25%" y="-60%" width="150%" height="220%" color-interpolation-filters="sRGB"><feGaussianBlur in="SourceAlpha" stdDeviation="{deviation}" result="blur"/><feFlood class="glow-{color}"/><feComposite in2="blur" operator="in"/><feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter>"#
            )
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

/// Colour class suffix of a node: its type, or `muted` for a type the picture does not define.
fn tone_of<'a>(geometry: &'a GeometryFile, node_id: &str) -> &'a str {
    geometry
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .map(|node| node.node_type.as_str())
        .filter(|kind| geometry.node_types.contains_key(*kind))
        .unwrap_or("muted")
}

fn layer(name: &str, items: Vec<String>) -> String {
    format!("  <!-- {name} -->\n  <g>\n  {}\n  </g>", items.join("\n  "))
}

/// Diagram SVG. The spec hash is in the data-spec-hash attribute: consumers use it to detect a stale picture.
/// `sequence` — the look of a sequence: the picture of another kind takes nothing from it.
pub fn render_svg(geometry: &GeometryFile, icons: &IconFolder, settings: &RenderSettings, sequence: &SequenceSettings) -> String {
    let look = (!geometry.trunks.is_empty()).then_some(sequence);
    let paints: Vec<Option<String>> = match look {
        Some(look) => geometry.edges.iter().map(|edge| step_paint(look, tone_of(geometry, &edge.from))).collect(),
        None => vec![None; geometry.edges.len()],
    };
    let [width, height] = geometry.view_box;
    let (width, height) = (number(width), number(height));
    let shadow = geometry.style.shadow == Switch::On;
    let lit = geometry.style.face == Face::Lit;
    let bodies: Vec<Body> = geometry.nodes.iter().map(|node| Body::of(node.volume, settings)).collect();
    // The lines end on the volumes; their labels and hints keep their places.
    let volumes: Vec<(Rect, [f64; 2])> = geometry
        .nodes
        .iter()
        .zip(&bodies)
        .filter(|(_, body)| **body != Body::Flat)
        .map(|(node, body)| ([node.x, node.y, node.x + node.width, node.y + node.height], body.reach()))
        .collect();
    let edges: Vec<EdgeGeometry> = geometry.edges.iter().map(|edge| EdgeGeometry { points: landed(&edge.points, &volumes), ..edge.clone() }).collect();
    let tiles = geometry.nodes.iter().zip(&bodies).filter(|(_, body)| matches!(body, Body::Tile(_)));
    let shadow_region = match &geometry.gantt {
        Some(_) => geometry.nodes.iter().fold([f64::MAX, f64::MAX], |[width, height], node| [width.min(node.width), height.min(node.height)]),
        None => SHADOW_REGION_NODE,
    };
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-label="{}" data-spec-hash="{}"{}>"#,
        escape(&geometry.title),
        escape(&geometry.spec_hash),
        geometry
            .source_version
            .as_ref()
            .map(|version| format!(r#" data-source-version="{}""#, escape(version)))
            .unwrap_or_default()
    );
    // The styles go here once the rest is written: the font subsets are chosen by the characters of the picture.
    let styles_at = svg.len();
    let _ = writeln!(
        svg,
        "  <defs>\n    {}{}\n    {}\n    {}{}{}\n  </defs>",
        arrow_markers(),
        look.map(|look| step_markers(&paints, look)).unwrap_or_default(),
        glow_filters(),
        if shadow { shadow_filter(&settings.node_shadow_layers, shadow_region) } else { String::new() },
        match lit {
            true => format!("\n    {}", lit_gradients(geometry.nodes.iter().map(|node| node_tone(&node.node_type, &geometry.node_types)))),
            false => String::new(),
        } + &match tiles.clone().next() {
            Some(_) => format!("\n    {}", tile_gradients(tiles.map(|(node, _)| (node_tone(&node.node_type, &geometry.node_types), node.width)))),
            None => String::new(),
        },
        // The backing of a hint has soft edges: a blurred rectangle, no outline.
        if geometry.edges.iter().any(|edge| edge.hint.is_some()) {
            "\n    <filter id=\"hint-soft\" filterUnits=\"objectBoundingBox\" x=\"-15%\" y=\"-30%\" width=\"130%\" height=\"160%\"><feGaussianBlur stdDeviation=\"5\"/></filter>"
        } else {
            ""
        }
    );
    let _ = writeln!(
        svg,
        r#"  <rect class="c-canvas" width="100%" height="100%"/>"#
    );
    if let Some(gantt) = &geometry.gantt {
        let bottom = gantt.bands.iter().map(|band| band.y + band.height).fold(gantt.header_y + gantt.header_height, f64::max);
        let _ = writeln!(svg, "{}", render_gantt_backdrop(gantt, bottom, icons));
        if shadow {
            let casts = geometry
                .nodes
                .iter()
                .zip(&gantt.items)
                .filter(|(node, _)| node.line == LineStyle::Solid)
                .map(|(node, item)| format!(r#"<path d="{}" class="node-shadow"/>"#, gantt_outline(node, item, gantt.wave)));
            let _ = writeln!(svg, "{}", layer("Shadows", vec![format!(r#"<g class="g-shadows">{}</g>"#, casts.collect::<String>())]));
        }
    }
    let _ = writeln!(
        svg,
        "{}",
        layer(
            "Frames",
            geometry
                .frames
                .iter()
                .map(|frame| render_frame(frame, &geometry.node_types, settings.container_fill_opacity))
                .collect()
        )
    );
    // A Gantt chart draws its diamonds over its bars.
    let mut order: Vec<usize> = (0..geometry.nodes.len()).collect();
    if let Some(gantt) = &geometry.gantt {
        order.sort_by_key(|&index| gantt.items[index].shape == GanttShape::Diamond);
    }
    let nodes = layer(
        "Nodes",
        order
            .iter()
            .map(|&index| (index, (&geometry.nodes[index], &bodies[index])))
            .map(|(index, (node, &body))| {
                if let Some(gantt) = &geometry.gantt {
                    let tint = gantt.bands.iter().find(|band| !band.turned && band.y <= node.y && node.y <= band.y + band.height).map_or(0, |band| band.tint);
                    return render_gantt_node(node, &gantt.items[index], gantt, &geometry.node_types, icons, tint, lit.then_some(settings.node_lit_line[0]));
                }
                // The trunk starts under the volume.
                let trunk = geometry.trunks.iter().find(|trunk| trunk.node == node.id).map(|trunk| TrunkGeometry {
                    from: [trunk.from[0], trunk.from[1] + body.reach()[1]],
                    ..trunk.clone()
                });
                let trunk = trunk.as_ref();
                let plain = if node.href.is_some() { r#" style="cursor:default""# } else { "" };
                let trunk = trunk.zip(look).map(|(trunk, look)| render_trunk(trunk, tone_of(geometry, &node.id), look, geometry.style.activations != Activations::Off, plain));
                // The bars of the node lie over its trunk, a nested one over the bar it is nested on.
                let fill = fill_class(&node.node_type, &geometry.node_types);
                let bars = geometry.activations.iter().filter(|bar| bar.node == node.id).map(|bar| render_bar(bar, &fill, plain));
                let trunk = trunk.map(|trunk| std::iter::once(trunk).chain(bars).collect::<Vec<_>>().join("\n    "));
                render_node(node, &geometry.frames, icons, &geometry.node_types, settings.node_corner_pixels, trunk, shadow, lit.then_some(settings.node_lit_line[0]), body)
            })
            .collect(),
    );
    // A sequence draws its nodes first: their trunks lie under the steps, and no step passes a node.
    if !geometry.trunks.is_empty() {
        let _ = writeln!(svg, "{nodes}");
    }
    let _ = writeln!(
        svg,
        "{}",
        layer("Relations", {
            let gaps = crossing_gaps(&edges);
            edges
                .iter()
                .zip(&gaps)
                .zip(&paints)
                .map(|((edge, gaps), paint)| render_edge(edge, gaps, look.map(|look| (look, paint.as_deref()))))
                .collect()
        })
    );
    // The words of the signals wait for their layer above the relation labels.
    let mut signal_words = String::new();
    if settings.signals && geometry.style.animation == Switch::On {
        // A dot on a line of its own colour is lost: where the steps take the colour of their source, the dots
        // take the colour of the text.
        let inked = look.is_some_and(|look| look.step_color == StepColor::Source);
        let tone = |id: &str| if inked { INK_CLASS.to_string() } else { format!("s-{}", tone_of(geometry, id)) };
        let tones = |edge: &EdgeGeometry| [tone(&edge.from), tone(&edge.to)];
        let signals: Vec<[String; 2]> = match look.filter(|look| look.signal_round) {
            Some(look) => {
                let (turns, period) = signal_round(&edges, look);
                let waves = look.signal_interval_seconds > 0.0;
                edges.iter().zip(turns).map(|(edge, turn)| { let tones = tones(edge); render_round_signal(edge, [&tones[0], &tones[1]], turn, period, waves) }).collect()
            }
            None => {
                let rhythms = signal_rhythms(&edges, settings);
                edges.iter().zip(rhythms).map(|(edge, rhythm)| { let tones = tones(edge); render_signal(edge, [&tones[0], &tones[1]], rhythm, settings) }).collect()
            }
        };
        let _ = writeln!(
            svg,
            "  <g class=\"signal-layer\" aria-hidden=\"true\">\n  {}\n  </g>",
            signals.iter().map(|[dots, _]| dots.as_str()).collect::<Vec<_>>().join("\n  ")
        );
        signal_words = signals.iter().map(|[_, words]| words.as_str()).filter(|words| !words.is_empty()).collect::<Vec<_>>().join("\n  ");
    }
    let _ = writeln!(
        svg,
        "  <g class=\"relationship-hit-overlay\">\n  {}\n  </g>",
        edges
            .iter()
            .map(render_hover_rail)
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    if geometry.trunks.is_empty() {
        let _ = writeln!(svg, "{nodes}");
    }
    let _ = writeln!(
        svg,
        "{}",
        layer(
            "Relation labels",
            geometry
                .edges
                .iter()
                .enumerate()
                .filter_map(|(index, edge)| {
                    let background = match settings.label_background {
                        LabelBackground::Always => true,
                        LabelBackground::Never => false,
                        LabelBackground::Auto => {
                            label_lies_over(geometry, index, settings.label_overlap_margin_pixels)
                        }
                    };
                    let tone = tone_of(geometry, &edge.from);
                    let paint = paints[index].as_deref();
                    // The plate of a label inside blocks of steps takes their colour.
                    let layers = edge.label.as_ref().filter(|_| look.is_some()).map(|label| {
                        let around = geometry.frames.iter().filter(|frame| background && frame.steps.contains(&edge.id));
                        plate_layers(&label.text_box, around, &geometry.node_types, settings.container_fill_opacity)
                    });
                    render_edge_label(edge, background, layers, tone, paint).or_else(|| render_lone_hint_sign(edge, tone, paint))
                })
                .collect()
        )
    );
    let _ = writeln!(
        svg,
        "{}",
        layer(
            "Frame titles",
            geometry
                .frames
                .iter()
                .map(|frame| {
                    // The title of a block that lies over a trunk: its plate keeps it readable, in the colour
                    // of its block and of the blocks around it.
                    let block = !frame.steps.is_empty();
                    let background = settings.label_background == LabelBackground::Always
                        || (block
                            && (geometry.trunks.iter().any(|trunk| overlaps(rect_of(&frame.title, 0.0), line_rect(trunk.from, trunk.to)))
                                || geometry.activations.iter().any(|bar| overlaps(rect_of(&frame.title, 0.0), bar_rect(bar)))));
                    let around = geometry.frames.iter().filter(|other| block && background && frame.steps.iter().all(|step| other.steps.contains(step)));
                    let layers = plate_layers(&frame.title, around, &geometry.node_types, settings.container_fill_opacity);
                    render_frame_title(frame, &geometry.node_types, background, look.map(|_| layers.as_str()))
                })
                .collect()
        )
    );
    if !signal_words.is_empty() {
        let _ = writeln!(svg, "  <g class=\"signal-layer\" aria-hidden=\"true\">\n  {signal_words}\n  </g>");
    }
    if let Some(legend) = &geometry.legend {
        let _ = writeln!(svg, "  {}", render_legend(legend, &geometry.node_types));
    }
    let hints: Vec<String> = geometry
        .edges
        .iter()
        .filter_map(|edge| render_hint(edge, tone_of(geometry, &edge.from), look.map_or(text::HINT_FONT, |look| look.hint_font_pixels)))
        .collect();
    if !hints.is_empty() {
        let _ = writeln!(svg, "  <g class=\"hint-layer\">\n  {}\n  </g>", hints.join("\n  "));
    }
    let _ = writeln!(
        svg,
        "  <script><![CDATA[\n{}\n  ]]></script>",
        compact_script(HOVER_JS)
    );
    if geometry.gantt.is_some() {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(TODAY_JS));
    }
    if geometry.frames.iter().any(|frame| !frame.steps.is_empty()) {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(BLOCK_HOVER_JS));
    }
    if let Some(look) = look.filter(|look| look.hover_round) {
        let chain = STEP_CHAIN_JS.replace("__SLOT__", &number(look.hover_slot_seconds)).replace("__FASTEST__", &number(look.hover_fastest_pixels_per_second));
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(&chain));
    }
    // A rule of the look of a sequence, of a lit face or of a volume goes only into a picture that uses it.
    let ink = if look.is_some_and(|look| look.step_color != StepColor::Neutral) { INK_CSS } else { "" };
    let gantt_css = if geometry.gantt.is_some() { without_block_comments(GANTT_CSS) } else { String::new() };
    let lit = if lit { lit_css(settings.node_lit_line[1]) } else { String::new() };
    let mut colors: BTreeMap<&str, ([bool; 2], [crate::tones::Tones; 2])> = BTreeMap::new();
    for (node, body) in geometry.nodes.iter().zip(&bodies).filter(|(_, body)| **body != Body::Flat) {
        let tone = node_tone(&node.node_type, &geometry.node_types);
        let entry = colors.entry(tone).or_insert_with(|| ([false; 2], side_tones(tone, &geometry.node_types, settings)));
        entry.0[usize::from(matches!(body, Body::Stack(_)))] = true;
    }
    let volume = if colors.is_empty() { String::new() } else { volume_css(&colors) };
    let styles = compact_styles(&with_light_fallbacks(&format!(
        "{}\n{}{ink}{lit}{volume}{gantt_css}",
        // What a pointer does not light fades as much as the model says for the kind of the picture.
        without_block_comments(STYLE_CSS).replace("__HOVER_DIM__", &number(1.0 - geometry.gantt.as_ref().map_or(look.map_or(settings.hover_fade, |look| look.hover_fade), |gantt| gantt.hover_fade))),
        node_type_css(&geometry.node_types)
    )));
    let fonts = crate::fonts::styles_for(&svg);
    svg.insert_str(styles_at, &format!("  <style><![CDATA[\n{fonts}\n{styles}\n  ]]></style>\n"));
    // After the fonts: the characters of the spec are not drawn and take no glyphs.
    if let Some(text) = &geometry.spec_text {
        let _ = writeln!(svg, "  {SPEC_OPEN}{}{SPEC_CLOSE}", text.replace(CDATA_END, CDATA_SPLIT));
    }
    // The layout the picture was drawn from: a sequence and a Gantt chart have none.
    if let Some(text) = &geometry.layout_text {
        let _ = writeln!(svg, "  {LAYOUT_OPEN}{}{LAYOUT_CLOSE}", text.replace(CDATA_END, CDATA_SPLIT));
    }
    svg.push_str("</svg>\n");
    svg
}

/// The text of the spec a picture carries, word for word as its file was; none in a picture drawn without one.
pub fn spec_in(svg: &str) -> Option<String> {
    carried(svg, SPEC_OPEN, SPEC_CLOSE)
}

/// The layout a picture of the search carries, one line of JSON; none in a sequence, a Gantt chart and a picture
/// drawn without one.
pub fn layout_in(svg: &str) -> Option<String> {
    carried(svg, LAYOUT_OPEN, LAYOUT_CLOSE)
}

/// The text of a metadata element of the picture, its CDATA sections joined back.
fn carried(svg: &str, open: &str, close: &str) -> Option<String> {
    let start = svg.find(open)? + open.len();
    let length = svg[start..].find(close)?;
    Some(svg[start..start + length].replace(CDATA_SPLIT, CDATA_END))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_cell_draws_its_bold_runs_and_escapes_the_rest() {
        assert_eq!(render_cell("id"), "id");
        assert_eq!(render_cell("<b>id</b>"), r#"<tspan font-weight="700">id</tspan>"#);
        assert_eq!(render_cell("<b>id</b> uuid"), r#"<tspan font-weight="700">id</tspan> uuid"#);
        assert_eq!(render_cell("a < b & c > d"), "a &lt; b &amp; c &gt; d");
        assert_eq!(render_cell("<i>x</i>"), "&lt;i&gt;x&lt;/i&gt;");
        assert_eq!(render_cell("<b>a&b</b><c>"), r#"<tspan font-weight="700">a&amp;b</tspan>&lt;c&gt;"#);
        // A broken tag never reaches the picture as markup.
        assert_eq!(render_cell("<b>id"), "&lt;b&gt;id");
    }

    /// The picture carries the spec word for word, the end of a CDATA section in it too, and gives it back.
    #[test]
    fn a_picture_gives_back_its_spec_word_for_word() {
        let text = "{\"title\": \"a]]>b\"}\n";
        let carried = format!("<svg>\n  {SPEC_OPEN}{}{SPEC_CLOSE}\n</svg>\n", text.replace(CDATA_END, CDATA_SPLIT));
        assert_eq!(spec_in(&carried).as_deref(), Some(text));
        assert_eq!(carried.matches(CDATA_END).count(), 2);
        assert_eq!(spec_in("<svg></svg>"), None);
    }

    /// Node types are styled by generated classes `c-<type>`, `t-<type>` and `s-<type>`. A class the styles write
    /// by hand with one of these names would repaint every node of that type.
    #[test]
    fn fixed_classes_do_not_take_node_type_names() {
        let types = crate::home::tests::home().node_types(None).unwrap();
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

    /// The region of the shadow holds every layer — three blurs and its offset — on the smallest node.
    #[test]
    fn the_shadow_region_holds_its_layers_on_the_smallest_node() {
        let filter = shadow_filter(&[[0.22, 1.5, 0.5, 2.0], [0.2, 7.0, 3.0, 8.0]], SHADOW_REGION_NODE);
        // 18 px left, 13 up, 24 right, 29 down on a node of 144 × 72, rounded out.
        assert!(filter.contains(r#"x="-13%" y="-19%" width="130%" height="160%""#), "{filter}");
        assert!(filter.contains(r#"<feGaussianBlur in="SourceAlpha" stdDeviation="7"/><feOffset dx="3" dy="8" result="cast1"/><feFlood class="node-shadow-paint" flood-opacity="0.2"/>"#));
        assert!(filter.ends_with(r#"<feMerge><feMergeNode in="layer0"/><feMergeNode in="layer1"/></feMerge></filter>"#));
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

    /// The short outline of a lit face passes the very points of the outline of the face.
    #[test]
    fn the_short_outline_is_the_outline_of_the_face() {
        let numbers = |path: &str| -> Vec<f64> {
            let spaced = path.replace('-', " -");
            spaced.split(|c: char| c.is_ascii_alphabetic() || c == ' ').filter(|part| !part.is_empty()).map(|part| part.parse().unwrap()).collect()
        };
        for (x, y, width, height) in [(24.0, 204.0, 216.0, 72.0), (10.5, 7.25, 144.0, 60.0), (0.0, 0.0, 12.0, 8.0)] {
            let face = numbers(&smooth_rect(x, y, width, height, NODE_CORNER_RADIUS));
            let short = smooth_rect_short(x, y, width, height, NODE_CORNER_RADIUS);
            // Back to absolute points: a line moves one coordinate, a curve takes three points from where it starts.
            let mut points = vec![numbers(&short)[..2].to_vec()];
            let mut at = [points[0][0], points[0][1]];
            for step in short[1..].split_inclusive(|c: char| c.is_ascii_alphabetic()).skip(1).zip(short.chars().filter(char::is_ascii_alphabetic).skip(1)) {
                let (values, command) = (numbers(step.0.trim_end_matches(|c: char| c.is_ascii_alphabetic())), step.1);
                match command {
                    'h' => at[0] += values[0],
                    'v' => at[1] += values[0],
                    'c' => {
                        points.push(vec![at[0] + values[0], at[1] + values[1]]);
                        points.push(vec![at[0] + values[2], at[1] + values[3]]);
                        at = [at[0] + values[4], at[1] + values[5]];
                    }
                    _ => continue,
                }
                points.push(at.to_vec());
            }
            let points: Vec<f64> = points.concat();
            assert_eq!(points.len(), face.len(), "{short}");
            assert!(points.iter().zip(&face).all(|(a, b)| (a - b).abs() < 0.03), "{short} against {face:?}");
        }
    }

    /// An end on the bottom of a node with a volume lies on the bottom of the volume, an end on the right of a
    /// stack on its right side; an end on another side, or on a flat node, stays.
    #[test]
    fn the_ends_of_a_line_land_on_the_volume() {
        let tile = ([100.0, 100.0, 300.0, 172.0], [0.0, 7.0]);
        let stack = ([400.0, 100.0, 600.0, 172.0], [6.0, 6.0]);
        let volumes = [tile, stack];
        // Into the bottom of the tile from below, and out of it downwards.
        assert_eq!(landed(&[[200.0, 300.0], [200.0, 172.0]], &volumes), [[200.0, 300.0], [200.0, 179.0]]);
        assert_eq!(landed(&[[200.0, 172.0], [200.0, 300.0], [350.0, 300.0]], &volumes), [[200.0, 179.0], [200.0, 300.0], [350.0, 300.0]]);
        // The right side of a tile, its top, a flat node: as they were.
        for points in [[[350.0, 136.0], [300.0, 136.0]], [[200.0, 20.0], [200.0, 100.0]], [[200.0, 400.0], [200.0, 372.0]]] {
            assert_eq!(landed(&points, &volumes), points);
        }
        // A stack: by its full reach into the bottom and into the right side.
        assert_eq!(landed(&[[500.0, 300.0], [500.0, 172.0]], &volumes), [[500.0, 300.0], [500.0, 178.0]]);
        assert_eq!(landed(&[[700.0, 136.0], [600.0, 136.0]], &volumes), [[700.0, 136.0], [606.0, 136.0]]);
        // A piece shorter than the reach keeps its end.
        assert_eq!(landed(&[[200.0, 177.0], [200.0, 172.0]], &volumes), [[200.0, 177.0], [200.0, 172.0]]);
    }

    #[test]
    fn rounds_corners_of_polyline() {
        assert_eq!(rounded_path(&[[0.0, 0.0], [100.0, 0.0]]), "M 0 0 L 100 0");
        assert_eq!(
            path_with_gaps(&[[0.0, 0.0], [100.0, 0.0]], &[[40.0, 0.0]]),
            "M 0 0 L 36 0 M 44 0 L 100 0"
        );
        assert_eq!(
            path_with_gaps(&[[0.0, 0.0], [100.0, 0.0]], &[[40.0, 0.0], [40.0, 0.0]]),
            "M 0 0 L 36 0 M 44 0 L 100 0"
        );
        assert_eq!(
            rounded_path(&[[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]]),
            "M 0 0 L 87.2 0 C 97.44 0 100 2.56 100 12.8 L 100 50"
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
    }

    #[test]
    fn svg_style_has_literal_before_var() {
        let svg = with_light_fallbacks(&without_block_comments(STYLE_CSS));
        assert!(svg.contains("stroke: #94a3b8; stroke: var(--arrow)"));
    }

    #[test]
    fn plate_masks_or_only_catches_cursor() {
        let text_box = TextBoxGeometry { x: 10.0, y: 20.0, width: 30.0, height: 14.0, size: 8.0 };
        assert_eq!(
            render_plate(&text_box, true, false),
            r#"<rect x="10" y="20" width="30" height="14" rx="3" class="c-mask"/>"#
        );
        assert_eq!(
            render_plate(&text_box, false, false),
            r#"<rect x="10" y="20" width="30" height="14" rx="3" fill="none" pointer-events="all"/>"#
        );
    }

    #[test]
    fn label_area_meets_a_line_within_the_margin() {
        let text_box = TextBoxGeometry { x: 10.0, y: 20.0, width: 30.0, height: 14.0, size: 8.0 };
        let area = rect_of(&text_box, 1.5);
        // A line through the text and a line just under the plate count; a line a clearance away does not.
        assert!(overlaps(area, line_rect([0.0, 27.0], [100.0, 27.0])));
        assert!(overlaps(area, line_rect([0.0, 35.0], [100.0, 35.0])));
        assert!(!overlaps(area, line_rect([0.0, 38.5], [100.0, 38.5])));
        assert!(!overlaps(area, line_rect([50.0, 0.0], [50.0, 100.0])));
    }

    fn frame(frame_type: Option<&str>) -> FrameGeometry {
        FrameGeometry {
            id: "f".to_string(),
            label: "Frame".to_string(),
            depth: 1,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 60.0,
            title: TextBoxGeometry { x: 4.0, y: 4.0, width: 40.0, height: 16.0, size: 9.0 },
            href: None,
            frame_type: frame_type.map(str::to_string),
            line: crate::spec::LineStyle::Dashed,
            steps: Vec::new(),
        }
    }

    #[test]
    fn typed_frame_takes_type_colours_and_pale_fill() {
        let types = crate::home::tests::home().node_types(None).unwrap();
        let plain = render_frame(&frame(None), &types, 0.3);
        assert!(plain.contains(r#"class="c-region line-dashed" stroke-width="1""#));
        assert!(!plain.contains("fill-opacity"));
        let typed = render_frame(&frame(Some("backend")), &types, 0.3);
        assert!(typed.contains(r#"class="c-backend line-dashed" fill-opacity="0.3" stroke-width="1""#));
        assert!(render_frame_title(&frame(None), &types, false, None).contains(r#"class="t-frame""#));
        let typed_title = render_frame_title(&frame(Some("backend")), &types, false, None);
        assert!(typed_title.contains(r#"class="t-backend""#));
        // The icon comes before the text, and the text moves right by the icon and the gap.
        // The icon centre lies on the centre line of the text: baseline 17, centre 0.32 em above it, icon 11 high.
        assert!(typed_title.contains(r#"class="semantic-sigil s-backend" transform="translate(8 8.62) scale(0.69)""#));
        assert!(typed_title.contains(r#"y="17""#));
        assert!(typed_title.contains(r#"<text x="23""#));
        let plain_title = render_frame_title(&frame(None), &types, false, None);
        assert!(!plain_title.contains("semantic-sigil"));
        assert!(plain_title.contains(r#"<text x="8""#));
    }

    #[test]
    fn frame_link_covers_the_title_only() {
        let types = crate::home::tests::home().node_types(None).unwrap();
        let mut linked = frame(Some("backend"));
        linked.href = Some("docs/dock.html".to_string());
        // The frame line and its fill are not a link.
        assert!(!render_frame(&linked, &types, 0.3).contains("<a "));
        let title = render_frame_title(&linked, &types, false, None);
        assert!(title.starts_with(r#"<a href="docs/dock.html" target="_top" class="diagram-link"><g data-frame-title="f" data-has-link="">"#));
        // The plate, the icon and the text are all inside the link.
        let inside = &title[..title.find("</a>").unwrap()];
        assert!(inside.contains("<rect") && inside.contains("semantic-sigil") && inside.contains("<text"));
        let plain = render_frame_title(&frame(Some("backend")), &types, false, None);
        assert!(plain.starts_with(r#"<g data-frame-title="f">"#));
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(escape(r#"a<b & "c""#), "a&lt;b &amp; &quot;c&quot;");
    }
}
