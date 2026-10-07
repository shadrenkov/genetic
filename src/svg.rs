//! Renderer: geometry → SVG with light and dark theme styles, an embedded font, icons and a hover
//! highlighting script. Computes no geometry: rounds polyline corners, escapes text, writes markup.
//! Markup, classes and attributes follow Archify; the source of each function is in docs/archify-map.md.

use crate::files::{
    EdgeGeometry, FrameGeometry, GeometryFile, LegendGeometry, NodeGeometry, TextBoxGeometry,
};
use crate::icons::IconFolder;
use crate::settings::{LabelBackground, NodeTypeStyle, RenderSettings};
use crate::text;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

const STYLE_CSS: &str = include_str!("../assets/style.css");
const HOVER_JS: &str = include_str!("../assets/hover.js");
const FONTS_CSS: &str = include_str!("../assets/fonts.css");

/// Line corner radius.
const CORNER_RADIUS: f64 = 8.0;
/// Brand icon: size and inset of the icon inside its plate.
const ICON_SIZE: f64 = 16.0;
const ICON_INSET: f64 = 3.0;
/// Node type icon: size.
const TYPE_MARK_SIZE: f64 = 11.0;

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
    let mut map = HashMap::new();
    let selector = "svg, svg[data-theme=\"light\"] {";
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

fn render_node(node: &NodeGeometry, icons: &IconFolder, types: &NodeTypes) -> String {
    let center_x = number(node.x + node.width / 2.0);
    // Name and description lines form one block centred in the space above the technology; without a description
    // the name sits slightly below the middle, as before.
    let description_lines: Vec<&str> = node
        .description
        .as_ref()
        .map(|description| description.text.lines().collect())
        .unwrap_or_default();
    let step = text::NODE_DESCRIPTION_LINE_STEP;
    let (area_top, area_bottom) = (node.y + 4.0, node.y + node.height - 15.0);
    let block_height = node.name.size + 4.0 + description_lines.len() as f64 * step;
    let block_top = area_top + (area_bottom - area_top - block_height) / 2.0;
    let name_y = if description_lines.is_empty() {
        node.y + node.height / 2.0 + 4.0
    } else {
        block_top + node.name.size * 0.8
    };
    let title: Vec<String> = [
        Some(&node.name),
        node.description.as_ref(),
        node.technology.as_ref(),
    ]
    .iter()
    .flatten()
    .map(|line| line.text.replace('\n', " "))
    .collect();
    let mut parts = vec![
        format!("<title>{}</title>", escape(&title.join(" · "))),
        format!(
            r#"<path d="{}" class="c-mask"/>"#,
            smooth_rect(node.x, node.y, node.width, node.height, 6.0)
        ),
        format!(
            r#"<path d="{}" class="{}{}" stroke-width="1.5"/>"#,
            smooth_rect(node.x, node.y, node.width, node.height, 6.0),
            fill_class(&node.node_type, types),
            node.line.class()
        ),
        render_type_mark(&node.node_type, types, node.x + 6.0, node.y + 6.0),
    ];
    if let Some(icon) = &node.icon {
        parts.push(render_icon(
            icon,
            icons,
            node.x + node.width - 22.0,
            node.y + 6.0,
        ));
    }
    parts.push(format!(
        r#"<text x="{center_x}" y="{}" class="t-primary" font-size="{}" font-weight="600" text-anchor="middle">{}</text>"#,
        number(name_y),
        number(node.name.size),
        escape(&node.name.text)
    ));
    if let Some(description) = &node.description {
        for (index, line) in description_lines.iter().enumerate() {
            parts.push(format!(
                r#"<text x="{center_x}" y="{}" class="t-muted" font-size="{}" text-anchor="middle">{}</text>"#,
                number(block_top + node.name.size + 4.0 + index as f64 * step + step * 0.8),
                number(description.size),
                escape(line)
            ));
        }
    }
    if let Some(technology) = &node.technology {
        parts.push(format!(
            r#"<text x="{center_x}" y="{}" class="{}" font-size="{}" text-anchor="middle">{}</text>"#,
            number(node.y + node.height - 8.0),
            accent_class(&node.node_type, types),
            number(technology.size),
            escape(&technology.text)
        ));
    }
    let group = format!(
        "<g id=\"node-{id}\" data-node-id=\"{id}\" data-node-label=\"{}\" data-node-kind=\"{}\"{} tabindex=\"0\">\n    {}\n  </g>",
        escape(&node.name.text),
        escape(&node.node_type),
        has_link(node.href.as_deref()),
        parts.join("\n    "),
        id = escape(&node.id)
    );
    wrap_in_link(node.href.as_deref(), group)
}

/// A frame without a type is neutral. A typed frame takes the stroke of its type and the type's node fill made
/// paler by `fill_opacity`: nested frames add up, so the nesting stays visible. Nodes are not affected: each has
/// an opaque plate under its own fill.
fn render_frame(frame: &FrameGeometry, types: &NodeTypes, fill_opacity: f64) -> String {
    let colors = match frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
        Some(kind) => format!(r#"c-{kind}{}" fill-opacity="{}"#, frame.line.class(), number(fill_opacity)),
        None => format!("c-region{}", frame.line.class()),
    };
    format!(
        r#"<path data-frame-id="{}" d="{}" class="{colors}" stroke-width="1"/>"#,
        escape(&frame.id),
        smooth_rect(frame.x, frame.y, frame.width, frame.height, 12.0),
    )
}

/// Label plate. With a background it masks what lies under the text; without one it is invisible and only
/// catches the cursor, so hover and links work over the same area either way.
fn render_plate(text_box: &TextBoxGeometry, background: bool) -> String {
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" {}/>"#,
        number(text_box.x),
        number(text_box.y),
        number(text_box.width),
        number(text_box.height),
        if background { r#"class="c-mask""# } else { r#"fill="none" pointer-events="all""# }
    )
}

/// Left, top, right, bottom.
type Rect = [f64; 4];

fn rect_of(text_box: &TextBoxGeometry, margin: f64) -> Rect {
    [
        text_box.x - margin,
        text_box.y - margin,
        text_box.x + text_box.width + margin,
        text_box.y + text_box.height + margin,
    ]
}

fn overlap(a: Rect, b: Rect) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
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
/// text makes it unreadable), a frame border, a node, another relation label or a frame title.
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
    lines
        .chain(borders)
        .chain(nodes)
        .chain(labels)
        .chain(titles)
        .any(|other| overlap(area, other))
}

fn render_frame_title(frame: &FrameGeometry, types: &NodeTypes, background: bool) -> String {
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
        r#"<g data-frame-title="{}"{}>{}{mark}<text x="{}" y="{}" class="{text_class}" font-size="{}" font-weight="600">{}</text></g>"#,
        escape(&frame.id),
        has_link(frame.href.as_deref()),
        render_plate(title, background),
        number(title.x + text::FRAME_TITLE_INSET + shift),
        number(title.y + text::FRAME_TITLE_BASELINE),
        number(title.size),
        escape(&frame.label)
    );
    wrap_in_link(frame.href.as_deref(), group)
}

fn render_edge(edge: &EdgeGeometry, gaps: &[[f64; 2]]) -> String {
    let (line_class, marker, _) = arrow_classes(&edge.variant);
    // A line cut by crossing gaps keeps its whole path in data-flow-d: the hover animation runs along it as one line.
    let flow = if gaps.is_empty() {
        String::new()
    } else {
        format!(r#" data-flow-d="{}""#, rounded_path(&edge.points))
    };
    format!(
        r#"<path {}{flow} d="{}" class="{line_class}{}" stroke-width="1.5" marker-end="url(#{marker})"/>"#,
        edge_attributes(edge),
        path_with_gaps(&edge.points, gaps),
        edge.line.class()
    )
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

fn render_edge_label(edge: &EdgeGeometry, background: bool) -> Option<String> {
    let label = edge.label.as_ref()?;
    let (_, _, text_class) = arrow_classes(&edge.variant);
    let text_box = &label.text_box;
    let center_x = number(text_box.x + text_box.width / 2.0);
    let lines: Vec<&str> = label.text.lines().collect();
    // A step badge adds room above the first line and below it. The first line is drawn in two parts: the number
    // centred in the circle and the rest after it; circle and rest are centred together on the plate.
    let badge = label
        .step_badge
        .then(|| lines.first().and_then(|line| text::split_step(line)))
        .flatten();
    let top = text_box.y + badge.map_or(0.0, |_| text::STEP_BADGE_TOP);
    let baseline = |index: usize| {
        top + text::EDGE_LABEL_BASELINE
            + index as f64 * text::EDGE_LABEL_LINE_STEP
            + if index > 0 && badge.is_some() { text::STEP_BADGE_GAP } else { 0.0 }
    };
    let mut parts = vec![render_plate(text_box, background)];
    for (index, line) in lines.iter().enumerate() {
        if let (0, Some((step, rest))) = (index, badge) {
            let left = text_box.x + (text_box.width - text::step_line_width(rest, text_box.size)) / 2.0;
            let center = left + text::STEP_BADGE_RADIUS;
            parts.push(format!(
                r#"<circle cx="{}" cy="{}" r="{}" class="step-badge"/><text x="{}" y="{}" class="{text_class}" font-size="{}" text-anchor="middle">{}</text>"#,
                number(center),
                number(baseline(0) - text::STEP_BADGE_RAISE_EM * text::STEP_BADGE_FONT),
                number(text::STEP_BADGE_RADIUS),
                number(center + text::step_number_shift(text::STEP_BADGE_FONT)),
                number(baseline(0)),
                number(text::STEP_BADGE_FONT),
                escape(step)
            ));
            if !rest.is_empty() {
                parts.push(format!(
                    r#"<text x="{}" y="{}" class="{text_class}" font-size="{}">{}</text>"#,
                    number(center + text::STEP_BADGE_RADIUS + text::STEP_BADGE_TEXT_GAP),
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
                top + lines.len() as f64 * text::EDGE_LABEL_LINE_STEP
                    + text::EDGE_TECHNOLOGY_LINE_STEP
                    + if badge.is_some() && !lines.is_empty() { text::STEP_BADGE_GAP } else { 0.0 }
            ),
            number(text::EDGE_TECHNOLOGY_FONT),
            escape(technology)
        ));
    }
    let group = format!("<g {}>{}</g>", edge_attributes(edge), parts.join(""));
    Some(wrap_in_link(edge.href.as_deref(), group))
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
            format!(r#"<marker id="{id}" markerWidth="10" markerHeight="7" refX="9" refY="3.5" orient="auto"><polygon points="0 0, 10 3.5, 0 7" class="m-{variant}"/></marker>"#)
        })
        .collect::<Vec<_>>()
        .join("\n    ")
}

/// Highlight glow via SVG filters: Safari does not draw CSS drop-shadow on elements inside SVG.
/// Name is glow-<colour>-<radius>, radius as in Archify's drop-shadow, blur is half the radius.
/// The filter region is the element's bounding box with margins for the blur: a node, a frame title, a relation
/// label. A region of the whole canvas is not used: WebKit stops drawing an element whose filter region is above
/// about 16 million device pixels — a diagram opened on the whole of a large window. A line cannot take these
/// filters — a straight relation has a zero-height bounding box; `hover.js` gives a line a filter of its own.
fn glow_filters() -> String {
    [("frontend", 3), ("frontend", 7), ("frontend", 10), ("database", 3), ("database", 7), ("emphasis", 4), ("emphasis", 5)]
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

fn layer(name: &str, items: Vec<String>) -> String {
    format!("  <!-- {name} -->\n  <g>\n  {}\n  </g>", items.join("\n  "))
}

/// Diagram SVG. The spec hash is in the data-spec-hash attribute: consumers use it to detect a stale picture.
pub fn render_svg(geometry: &GeometryFile, icons: &IconFolder, settings: &RenderSettings) -> String {
    let [width, height] = geometry.view_box;
    let (width, height) = (number(width), number(height));
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-labelledby="diagram-title" data-spec-hash="{}"{}>"#,
        escape(&geometry.spec_hash),
        geometry
            .source_version
            .as_ref()
            .map(|version| format!(r#" data-source-version="{}""#, escape(version)))
            .unwrap_or_default()
    );
    let _ = writeln!(
        svg,
        r#"  <title id="diagram-title">{}</title>"#,
        escape(&geometry.title)
    );
    let styles = with_light_fallbacks(&format!(
        "{}\n{}",
        without_block_comments(STYLE_CSS),
        node_type_css(&geometry.node_types)
    ));
    let _ = writeln!(svg, "  <style><![CDATA[\n{FONTS_CSS}\n{styles}  ]]></style>");
    let _ = writeln!(
        svg,
        "  <defs>\n    {}\n    {}\n  </defs>",
        arrow_markers(),
        glow_filters()
    );
    let _ = writeln!(
        svg,
        r#"  <rect class="c-canvas" width="100%" height="100%"/>"#
    );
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
    let _ = writeln!(
        svg,
        "{}",
        layer("Relations", {
            let gaps = crossing_gaps(&geometry.edges);
            geometry
                .edges
                .iter()
                .zip(&gaps)
                .map(|(edge, gaps)| render_edge(edge, gaps))
                .collect()
        })
    );
    let _ = writeln!(
        svg,
        "  <g class=\"relationship-hit-overlay\">\n  {}\n  </g>",
        geometry
            .edges
            .iter()
            .map(render_hover_rail)
            .collect::<Vec<_>>()
            .join("\n  ")
    );
    let _ = writeln!(
        svg,
        "{}",
        layer(
            "Nodes",
            geometry
                .nodes
                .iter()
                .map(|node| render_node(node, icons, &geometry.node_types))
                .collect()
        )
    );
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
                    render_edge_label(edge, background)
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
                    render_frame_title(
                        frame,
                        &geometry.node_types,
                        settings.label_background == LabelBackground::Always,
                    )
                })
                .collect()
        )
    );
    if let Some(legend) = &geometry.legend {
        let _ = writeln!(svg, "  {}", render_legend(legend, &geometry.node_types));
    }
    let _ = writeln!(
        svg,
        "  <script><![CDATA[\n{}\n  ]]></script>",
        without_block_comments(HOVER_JS)
    );
    svg.push_str("</svg>\n");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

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
            render_plate(&text_box, true),
            r#"<rect x="10" y="20" width="30" height="14" rx="3" class="c-mask"/>"#
        );
        assert_eq!(
            render_plate(&text_box, false),
            r#"<rect x="10" y="20" width="30" height="14" rx="3" fill="none" pointer-events="all"/>"#
        );
    }

    #[test]
    fn label_area_meets_a_line_within_the_margin() {
        let text_box = TextBoxGeometry { x: 10.0, y: 20.0, width: 30.0, height: 14.0, size: 8.0 };
        let area = rect_of(&text_box, 1.5);
        // A line through the text and a line just under the plate count; a line a clearance away does not.
        assert!(overlap(area, line_rect([0.0, 27.0], [100.0, 27.0])));
        assert!(overlap(area, line_rect([0.0, 35.0], [100.0, 35.0])));
        assert!(!overlap(area, line_rect([0.0, 38.5], [100.0, 38.5])));
        assert!(!overlap(area, line_rect([50.0, 0.0], [50.0, 100.0])));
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
        assert!(render_frame_title(&frame(None), &types, false).contains(r#"class="t-frame""#));
        let typed_title = render_frame_title(&frame(Some("backend")), &types, false);
        assert!(typed_title.contains(r#"class="t-backend""#));
        // The icon comes before the text, and the text moves right by the icon and the gap.
        // The icon centre lies on the centre line of the text: baseline 17, centre 0.32 em above it, icon 11 high.
        assert!(typed_title.contains(r#"class="semantic-sigil s-backend" transform="translate(8 8.62) scale(0.69)""#));
        assert!(typed_title.contains(r#"y="17""#));
        assert!(typed_title.contains(r#"<text x="23""#));
        let plain_title = render_frame_title(&frame(None), &types, false);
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
        let title = render_frame_title(&linked, &types, false);
        assert!(title.starts_with(r#"<a href="docs/dock.html" target="_top" class="diagram-link"><g data-frame-title="f" data-has-link="">"#));
        // The plate, the icon and the text are all inside the link.
        let inside = &title[..title.find("</a>").unwrap()];
        assert!(inside.contains("<rect") && inside.contains("semantic-sigil") && inside.contains("<text"));
        let plain = render_frame_title(&frame(Some("backend")), &types, false);
        assert!(plain.starts_with(r#"<g data-frame-title="f">"#));
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(escape(r#"a<b & "c""#), "a&lt;b &amp; &quot;c&quot;");
    }
}
