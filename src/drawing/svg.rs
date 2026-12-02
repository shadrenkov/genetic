//! Renderer: geometry → SVG. Writes the document — its root, definitions, layers, hover scripts and what it carries —
//! and draws the nodes with their icons, pictures, tables, children and tags, the frames, the grid, the legend, a
//! Gantt chart and the trunks of a sequence. The relations are drawn by `lines`; the style sheet and the font come
//! from `styles`. Computes no geometry: rounds the corners of boxes, escapes text, writes markup. Markup, classes and
//! attributes follow Archify; see THIRD_PARTY_NOTICES.md.

use crate::picture::{BandTitleGeometry, GridLine, BarGeometry, GridGeometry, ChildGeometry, ChildrenGeometry, EdgeGeometry, FrameGeometry, GanttGeometry, GanttItem, GanttShape, GeometryFile, LabelPlace, LegendGeometry, NodeGeometry, PictureGeometry, PlateGeometry, TableGeometry, TagsGeometry, TextBoxGeometry, TrunkGeometry};
use crate::project::IconFolder;
use crate::looks::{BandShape, LineLook, NodeTypes};
use crate::settings::{RenderSettings, SequenceSettings, StepColor};
use crate::picture::{CDATA_END, CDATA_SPLIT, LAYOUT_CLOSE, LAYOUT_OPEN, SPEC_CLOSE, SPEC_OPEN};
use crate::spec::{Face, LineStyle, Switch, Volume};
use crate::looks::line_rect;
use crate::pixels::{Area, overlaps};
use crate::drawing::styles::{
    BAND_CSS, GANTT_CSS, GRID_CSS, HINT_CSS, INK_CSS, LEGEND_FOCUS_CSS, STYLE_CSS, Tones, children_css, compact_script, compact_styles, focus_css,
    font_styles, lit_css, node_type_css, side_tones, tags_css, volume_css, with_light_fallbacks, without_block_comments,
};
use crate::drawing::lines::{
    INK_CLASS, Merged, arrow_markers, band_classes, hint_attribute, band_groups, crossing_fades, crossing_gaps, cut_under_heads, head_markers, label_inside_band, label_lies_over,
    drawn_on, landed, legend_band, legend_band_edge, line_look, merged_stretches, render_band_group, render_band_parts, render_edge, render_edge_label,
    render_hover_rail, render_round_signal, render_signal, shared_dashed_ends, signal_rhythms, signal_round, step_dash,
    step_markers, step_paint, typed_markers,
};
use crate::text;
use std::collections::BTreeMap;
use std::fmt::Write;
use crate::looks::{NODE_CORNER_RADIUS, SMOOTH_EXTENT, SMOOTH_HANDLE, corner_extent};
use crate::text::number;
use crate::shapes::{Outline, Paint, TextPlace};

/// The node type whose colours a grid takes: its rows, its columns and its table, when they name no type of their own.
pub(crate) const GRID_TYPE: &str = "grid";
/// The hover script of every picture.
const HOVER_JS: &str = include_str!("../../assets/hover.js");
/// The hint script, written only into a picture with a hint. It counts its delay in milliseconds.
const HINT_JS: &str = include_str!("../../assets/hint.js");
const MILLISECONDS: f64 = 1000.0;
/// The today script of a Gantt chart, written only into its picture.
const TODAY_JS: &str = include_str!("../../assets/today.js");
/// The hover of the table of a grid, written only into a picture that has one.
const GRID_JS: &str = include_str!("../../assets/grid.js");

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

/// Hover of the types of the legend over the relations, written only into a picture with a typed relation. The hover
/// script lights the nodes of a pointed type and the relations between them; this one runs after it and lights every
/// relation of that type too — its line, its label —, wherever its ends are; of every type a label of a group names.
const KIND_HOVER_JS: &str = r#"
(function () {
  var script = document.currentScript;
  var svg = script && script.closest ? script.closest('svg') : document.documentElement;
  if (!svg) return;
  function light(e) {
    var item = e.target && e.target.closest && (e.target.closest('[data-legend-kinds]') || e.target.closest('[data-legend-semantic-kind]'));
    if (!item) return;
    var kinds = (item.getAttribute('data-legend-kinds') || item.getAttribute('data-legend-semantic-kind')).split(' ');
    svg.querySelectorAll('[data-edge-kind]').forEach(function (el) {
      if (kinds.some(function (kind) { return el.getAttribute('data-edge-kind') === kind; })) el.setAttribute('data-focus-match', '');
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

/// Frame corner radius: of a frame of nodes and of the outer border of a table.
pub(crate) const FRAME_CORNER_RADIUS: f64 = 12.0;
/// The width of the border of a frame, pixels.
pub(crate) const FRAME_BORDER_WIDTH: f64 = 1.0;

/// The outline of a frame: its width in pixels and its share of opacity. A sequence takes both from its model;
/// another picture draws `FrameOutline::PLAIN`.
#[derive(Debug, Clone, Copy)]
struct FrameOutline {
    width: f64,
    opacity: f64,
}

impl FrameOutline {
    const PLAIN: FrameOutline = FrameOutline { width: FRAME_BORDER_WIDTH, opacity: 1.0 };

    fn of(look: Option<&SequenceSettings>) -> FrameOutline {
        look.map_or(Self::PLAIN, |look| FrameOutline { width: look.frame_width_pixels, opacity: look.frame_opacity })
    }

    /// The attributes of the outline: its width, and its opacity where it is not whole.
    fn attributes(self) -> String {
        let opacity = match self.opacity == Self::PLAIN.opacity {
            true => String::new(),
            false => format!(r#" stroke-opacity="{}""#, number(self.opacity)),
        };
        format!(r#"stroke-width="{}"{opacity}"#, number(self.width))
    }
}

/// Brand icon: size and inset of the icon inside its plate.
pub(crate) const ICON_SIZE: f64 = 16.0;
const ICON_INSET: f64 = 3.0;
/// Node type icon: size.
pub(crate) const TYPE_MARK_SIZE: f64 = 11.0;
/// The side of the square a type icon is drawn in, which `TYPE_MARK_SIZE` scales.
pub(crate) const TYPE_MARK_SQUARE: f64 = 16.0;
/// How far the type icon and the brand icon of a node stand in from its top corners.
pub(crate) const NODE_MARK_INSET: f64 = 6.0;
pub(crate) const NODE_BORDER_WIDTH: f64 = 1.5;
/// The frame of a child of a node: the share of a node's corner radius its corners take, the width of its border.
pub(crate) const CHILD_CORNER_SHARE: f64 = 0.5;
pub(crate) const CHILD_BORDER_WIDTH: f64 = 1.0;
pub(crate) const CHILD_BORDER_OPACITY: f64 = 0.6;
/// The weights of the text of a picture: the plain text — descriptions, labels, cells — takes the font's own; a name
/// or a title — of a node, a frame, a band, a group, a tag, a milestone, the legend — `NAME_WEIGHT`; the name of a
/// child `CHILD_NAME_WEIGHT`, between the plain text and the name of its node; a number on a plate and a bold run of a
/// cell `BOLD_WEIGHT`.
const NAME_WEIGHT: u32 = 600;
pub(crate) const CHILD_NAME_WEIGHT: u32 = 500;
const BOLD_WEIGHT: u32 = 700;


/// Icon of a node with an undefined type.
pub(crate) const NEUTRAL_MARK_SHAPE: &str = r#"<rect x="3" y="3" width="10" height="10" rx="2"/><circle cx="8" cy="8" r="1.2" class="sigil-fill"/>"#;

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

/// A scale rounded to four decimal places, as `number4` writes it: a length computed from it lands where the markup
/// puts it.
pub(crate) fn scale4(value: f64) -> f64 {
    (value * 10000.0).round() / 10000.0
}

/// Number for a scale: four decimal places.
pub(crate) fn number4(value: f64) -> String {
    format!("{}", scale4(value))
}

/// A share of a period for `keyTimes`: four decimals, so that a long path keeps its timing.
pub(crate) fn share(value: f64) -> String {
    format!("{}", (value.clamp(0.0, 1.0) * 10000.0).round() / 10000.0)
}

/// Rectangle with smooth corners of the given radius, as a path.
fn smooth_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> String {
    smooth_rect_corners(x, y, width, height, radius, [false; 4])
}

/// Rectangle with smooth corners of the given radius, as a path; a corner marked `square` — top-left, top-right,
/// bottom-right, bottom-left — stays square.
fn smooth_rect_corners(x: f64, y: f64, width: f64, height: f64, radius: f64, square: [bool; 4]) -> String {
    let round = corner_extent(radius, width, height);
    let [top_left, top_right, bottom_right, bottom_left] = square.map(|square| if square { 0.0 } else { round });
    let handle = |extent: f64| extent * SMOOTH_HANDLE;
    let (right, bottom) = (x + width, y + height);
    let n = number;
    format!(
        "M {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} L {} {} C {} {} {} {} {} {} Z",
        n(x + top_left), n(y), n(right - top_right), n(y),
        n(right - handle(top_right)), n(y), n(right), n(y + handle(top_right)), n(right), n(y + top_right),
        n(right), n(bottom - bottom_right),
        n(right), n(bottom - handle(bottom_right)), n(right - handle(bottom_right)), n(bottom), n(right - bottom_right), n(bottom),
        n(x + bottom_left), n(bottom),
        n(x + handle(bottom_left)), n(bottom), n(x), n(bottom - handle(bottom_left)), n(x), n(bottom - bottom_left),
        n(x), n(y + top_left),
        n(x), n(y + handle(top_left)), n(x + handle(top_left)), n(y), n(x + top_left), n(y),
    )
}

/// The corners of a frame that lie on the border of another frame of nodes — the cells of a grid share their
/// borders —: square, so a shared border runs whole between its outer corners. Top-left, top-right, bottom-right,
/// bottom-left. Other frames keep apart, and a block of steps is never square.
pub(crate) fn square_corners(frame: &FrameGeometry, frames: &[FrameGeometry]) -> [bool; 4] {
    if !frame.steps.is_empty() {
        return [false; 4];
    }
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    let on_border = |(px, py): (f64, f64), other: &FrameGeometry| {
        let (other_right, other_bottom) = (other.x + other.width, other.y + other.height);
        let near = |a: f64, b: f64| (a - b).abs() < CORNER_TOLERANCE_PIXELS;
        let within = |value: f64, low: f64, high: f64| value > low - CORNER_TOLERANCE_PIXELS && value < high + CORNER_TOLERANCE_PIXELS;
        ((near(py, other.y) || near(py, other_bottom)) && within(px, other.x, other_right))
            || ((near(px, other.x) || near(px, other_right)) && within(py, other.y, other_bottom))
    };
    [(frame.x, frame.y), (right, frame.y), (right, bottom), (frame.x, bottom)].map(|corner| {
        frames.iter().any(|other| !std::ptr::eq(other, frame) && other.steps.is_empty() && !other.cell && on_border(corner, other))
    })
}

/// A corner lies on another frame's border when it is this close to it, pixels: the rounding of the geometry.
const CORNER_TOLERANCE_PIXELS: f64 = 0.011;

/// The band of the grid beside each side of a band drawn as a frame — top, right, bottom, left —: another band whose
/// side lies on the same line with the same ends. A shared border is drawn once, apart from the outlines of the two
/// bands (`band_dividers`); a frame that is no band, and a cell of a table, shares no side.
pub(crate) fn shared_sides(frame: &FrameGeometry, frames: &[FrameGeometry]) -> [Option<usize>; 4] {
    if !frame.band || frame.cell {
        return [None; 4];
    }
    let near = |a: f64, b: f64| (a - b).abs() < CORNER_TOLERANCE_PIXELS;
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    let beside = |side: usize, other: &FrameGeometry| {
        let (other_right, other_bottom) = (other.x + other.width, other.y + other.height);
        let across = |low: f64, high: f64, other_low: f64, other_high: f64| near(low, other_low) && near(high, other_high);
        match side {
            0 => near(frame.y, other_bottom) && across(frame.x, right, other.x, other_right),
            1 => near(right, other.x) && across(frame.y, bottom, other.y, other_bottom),
            2 => near(bottom, other.y) && across(frame.x, right, other.x, other_right),
            _ => near(frame.x, other_right) && across(frame.y, bottom, other.y, other_bottom),
        }
    };
    [0, 1, 2, 3].map(|side| {
        frames.iter().position(|other| !std::ptr::eq(other, frame) && other.band && !other.cell && beside(side, other))
    })
}

/// The borders two bands of the grid drawn as frames share, each once, after the frames. Its line is the line of the
/// band on either side that sets one — of two the earlier, the upper or the left one —, else the `border` of the grid,
/// as a line between two bands of a table; its colour is that of the typed band — of two the earlier —, else the
/// colour of a band. It is a side of both bands: lit when either of them is.
fn band_dividers(frames: &[FrameGeometry], types: &NodeTypes) -> Vec<String> {
    let mut dividers = Vec::new();
    for frame in frames {
        let sides = shared_sides(frame, frames);
        // The right and the bottom side: the band beside is the later one.
        for side in [1, 2] {
            let Some(later) = sides[side] else { continue };
            let other = &frames[later];
            let (line, owner) = divider(frame, other, types);
            let class = match owner.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
                Some(kind) => format!(r#"s-{kind}{}" stroke="currentColor" fill="none"#, line.class()),
                None => format!("grid-line{}", line.class()),
            };
            let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
            let path = match side {
                1 => format!("M {} {} V {}", number(right), number(frame.y), number(bottom)),
                _ => format!("M {} {} H {}", number(frame.x), number(bottom), number(right)),
            };
            // Both bands are named: the border is a side of each, lit when either is — the band whose colour it
            // takes first.
            let beside = if std::ptr::eq(owner, frame) { other } else { frame };
            dividers.push(format!(
                r#"<path data-frame-outline="{} {}" d="{path}" class="{class}" stroke-width="{}"/>"#,
                escape(&owner.id),
                escape(&beside.id),
                number(FRAME_BORDER_WIDTH)
            ));
        }
    }
    dividers
}

/// The border two bands of the grid share — `frame` the upper or the left one, `other` the band after it —: its line,
/// that of the band on either side that sets one, of two the earlier, else the `border` of the grid; and the band whose
/// colour it takes, the typed one, of two the earlier.
pub(crate) fn divider<'a>(frame: &'a FrameGeometry, other: &'a FrameGeometry, types: &NodeTypes) -> (LineStyle, &'a FrameGeometry) {
    let line = match (frame.divider, other.divider) {
        (None, _) => frame.line,
        (Some(_), None) => other.line,
        (Some(border), Some(_)) => border,
    };
    let typed = |band: &FrameGeometry| band.frame_type.as_deref().filter(|kind| types.contains_key(*kind)).is_some();
    (line, if typed(frame) || !typed(other) { frame } else { other })
}

/// The outline of a frame with smooth corners — `square` as in `smooth_rect_corners` — without the sides marked
/// `lost` (top, right, bottom, left), as open pieces of one path. Both corners of a lost side are square.
fn outline_without(frame: &FrameGeometry, square: [bool; 4], lost: [bool; 4]) -> String {
    let (x, y, width, height) = (frame.x, frame.y, frame.width, frame.height);
    let round = corner_extent(FRAME_CORNER_RADIUS, width, height);
    // The extents of the corners after each side: top-right, bottom-right, bottom-left, top-left.
    let extent = |corner: usize| if square[corner] { 0.0 } else { round };
    let (right, bottom) = (x + width, y + height);
    let vertex = [[right, y], [right, bottom], [x, bottom], [x, y]];
    let direction = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
    // The corner after side `side` is the vertex `side`, its extent that of `square[side + 1]`.
    let after = |side: usize| extent((side + 1) % 4);
    let start = |side: usize| {
        let (point, reach) = (vertex[(side + 3) % 4], after((side + 3) % 4));
        [point[0] + direction[side][0] * reach, point[1] + direction[side][1] * reach]
    };
    let end = |side: usize| {
        let (point, reach) = (vertex[side], after(side));
        [point[0] - direction[side][0] * reach, point[1] - direction[side][1] * reach]
    };
    let first = (0..4).find(|&side| lost[side]).map_or(0, |side| side + 1);
    let mut path = String::new();
    let mut open = false;
    for step in 0..4 {
        let side = (first + step) % 4;
        if lost[side] {
            open = false;
            continue;
        }
        if !open {
            let [px, py] = start(side);
            let _ = write!(path, "M {} {} ", number(px), number(py));
            open = true;
        }
        let [px, py] = end(side);
        let _ = write!(path, "L {} {} ", number(px), number(py));
        let next = (side + 1) % 4;
        if !lost[next] {
            let (point, handle) = (vertex[side], after(side) * SMOOTH_HANDLE);
            let [nx, ny] = start(next);
            let _ = write!(
                path,
                "C {} {} {} {} {} {} ",
                number(point[0] - direction[side][0] * handle),
                number(point[1] - direction[side][1] * handle),
                number(point[0] + direction[next][0] * handle),
                number(point[1] + direction[next][1] * handle),
                number(nx),
                number(ny)
            );
        }
    }
    path.trim_end().to_string()
}

/// The outline of `smooth_rect` written short: relative steps, no space before a minus sign. A lit face draws its
/// outline once more, so every byte of it counts per node.
fn smooth_rect_short(x: f64, y: f64, width: f64, height: f64, radius: f64) -> String {
    let extent = corner_extent(radius, width, height);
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

pub(crate) fn wrap_in_link(href: Option<&str>, body: String) -> String {
    match href {
        Some(href) => format!(
            r#"<a href="{}" target="_top" class="diagram-link">{body}</a>"#,
            escape(href)
        ),
        None => body,
    }
}

/// Marks an element with a link: styles use it to choose the cursor and highlight strength.
pub(crate) fn has_link(href: Option<&str>) -> &'static str {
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
        number(size / TYPE_MARK_SQUARE)
    )
}

fn render_icon(icon: &str, icons: &IconFolder, x: f64, y: f64) -> String {
    render_icon_placed(icon, icons, &format!("translate({} {})", number(x), number(y)))
}

/// A brand icon of `size` pixels, its top left corner at `x`, `y`: the icon of a node scaled down.
fn render_icon_sized(icon: &str, icons: &IconFolder, x: f64, y: f64, size: f64) -> String {
    render_icon_placed(icon, icons, &format!("translate({} {}) scale({})", number(x), number(y), number4(size / ICON_SIZE)))
}

/// A brand icon on its plate, placed by `transform`; a placeholder sign when it has no file.
pub(crate) fn render_icon_placed(icon: &str, icons: &IconFolder, transform: &str) -> String {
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
        r#"<g aria-hidden="true" data-brand-mark="{}" class="brand-mark" transform="{transform}"><rect width="{size}" height="{size}" rx="4" class="brand-mark-badge"/>{content}<rect width="{size}" height="{size}" rx="4" class="brand-mark-frame"/></g>"#,
        escape(icon),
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
            true => format!(r#"<tspan font-weight="{BOLD_WEIGHT}">{}</tspan>"#, escape(&run.text)),
            false => escape(&run.text),
        })
        .collect()
}

/// The opacity of the rule under the top block of a node with a table, over the colour of the node border.
pub(crate) const TABLE_RULE_OPACITY: f64 = 0.45;

/// Table of a node: a rule under the top block in the colour of the node border, paler, then the columns, each
/// one text element with a piece per cell — the first column in the colour of the name, the others muted. An
/// empty cell draws nothing. The colours come from the classes every picture has: no style rule of its own.
fn render_table(node: &NodeGeometry, table: &TableGeometry, types: &NodeTypes) -> String {
    // A shaped node's rule spans the room its padding leaves, under its texts there.
    let [left, top, width, _] = node.content_box();
    let rule = top + table.top_height;
    let mut markup = format!(
        r#"<g class="s-{}" font-size="{}"><path d="M{} {}H{}" stroke="currentcolor" stroke-opacity="{}" fill="none"/>"#,
        if types.contains_key(&node.node_type) { escape(&node.node_type) } else { "muted".to_string() },
        number(table.size),
        number(left),
        number(rule),
        number(left + width),
        number(TABLE_RULE_OPACITY),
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
    let paint = match corner {
        "auto" => format!(r#"class="{}""#, accent_class(&node.node_type, types)),
        "empty" => r#"class="c-canvas""#.to_string(),
        color => format!(r#"fill="{}""#, escape(color)),
    };
    let tone = if types.contains_key(&node.node_type) { node.node_type.as_str() } else { "muted" };
    corner_paths([node.x + node.width, node.y + node.height], [NODE_CORNER_RADIUS, NODE_BORDER_WIDTH], cut, &paint, tone)
}

/// The cut corner of a box whose lower right vertex is `[right, bottom]` and whose `[radius, border]` are those of
/// its outline: the fill in `paint`, the hypotenuse in the stroke of `tone`. `cut` — the length of the legs.
fn corner_paths([right, bottom]: [f64; 2], [radius, border]: [f64; 2], cut: f64, paint: &str, tone: &str) -> String {
    let inset = border / 4.0;
    let (inner_right, inner_bottom) = (right - inset, bottom - inset);
    let extent = radius * SMOOTH_EXTENT - inset;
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
    format!(
        r#"<path d="{fill}" {paint}/><path d="M {} {} L {} {}" class="node-corner s-{tone}" stroke-width="{}"/>"#,
        n(right), n(bottom - cut),
        n(right - cut), n(bottom),
        n(border),
    )
}

/// The plate of a tag: a group the hover finds by the tag's id, a rounded box in the fill of the tag, its picture and
/// its label in the text colour of the tag. The group sets the text colour as `fill`, `color` and `--text`, so a
/// picture drawn in `var(--text)` or `currentColor` takes the colour of the label and reads on the fill in either
/// theme.
pub(crate) fn render_tag_plate(plate: &PlateGeometry, icons: &IconFolder) -> String {
    plate_group(plate, icons, &format!(r#" data-tag-id="{}"{}"#, escape(&plate.tag), hint_attribute(plate.hint.as_deref())))
}

/// The group of a plate with these attributes before its class: the id the hover finds, or none where the group
/// around the plate carries it.
fn plate_group(plate: &PlateGeometry, icons: &IconFolder, attributes: &str) -> String {
    let picture = plate.picture.as_ref().map(|picture| render_picture(picture, icons, 0.0)).unwrap_or_default();
    let label = plate
        .label
        .as_ref()
        .map(|label| {
            format!(
                r#"<text x="{}" y="{}" font-size="{}" font-weight="{NAME_WEIGHT}">{}</text>"#,
                number(plate.label_x),
                number(label.y),
                number(label.size),
                escape(&label.text)
            )
        })
        .unwrap_or_default();
    format!(
        r#"<g{attributes} class="tag-{index}-text"><rect x="{}" y="{}" width="{}" height="{}" rx="{}" class="tag-{index}"/>{picture}{label}</g>"#,
        number(plate.x),
        number(plate.y),
        number(plate.width),
        number(plate.height),
        number(plate.corner),
        index = plate.index
    )
}

/// The plates of the tags of a node, in their order.
fn render_plates(tags: &TagsGeometry, icons: &IconFolder) -> String {
    tags.plates.iter().map(|plate| render_tag_plate(plate, icons)).collect::<Vec<_>>().join("")
}

/// The class of the author's CSS of a type, with a leading space; none for a type without CSS.
fn css_class(kind: &str, types: &NodeTypes) -> String {
    types.get(kind).filter(|style| !style.css.is_empty()).map(|_| format!(" css-{kind}")).unwrap_or_default()
}

/// The body of a node in a group of its type's CSS: the author's filter and opacity lie under the glow and the
/// dimming of the hover, which the group of the node takes, instead of replacing them on one element.
fn in_css_group(body: String, kind: &str, types: &NodeTypes) -> String {
    match css_class(kind, types) {
        class if class.is_empty() => body,
        class => format!(r#"<g class="{}">{body}</g>"#, class.trim_start()),
    }
}

/// The class of the outline of an element whose type has CSS — the border of a box, a line —: it takes the stroke
/// declarations, which a group passes to no shape that sets its own stroke.
fn outline_class(kind: &str, types: &NodeTypes) -> String {
    types.get(kind).filter(|style| !style.css.is_empty()).map(|_| format!(" outline-{kind}")).unwrap_or_default()
}

/// The attribute `class` of the types an element is made of, `type-<id>` each, what a page styles it by: empty for
/// an element of no type.
fn type_classes(lineage: &[String]) -> String {
    match lineage.is_empty() {
        true => String::new(),
        false => format!(r#" class="{}""#, type_list(lineage).trim_start()),
    }
}

/// The classes `type-<id>` of the types an element is made of, each after a space, to join the classes of a shape.
pub(crate) fn type_list(lineage: &[String]) -> String {
    lineage.iter().map(|id| format!(" type-{}", escape(id))).collect()
}

/// One child of a node: its frame in its fill and the border of its type or of its parent's, the type mark at the
/// left and the brand icon at the right on the line of the name, the name and the muted description; the cut
/// corner the author gave it. No hover attribute: the pointer on a child is the pointer on its node. A child with a
/// hint is a group that carries it: inside the group of its node, it wins over its node's hint.
fn render_child(child: &ChildGeometry, children: &ChildrenGeometry, icons: &IconFolder, types: &NodeTypes) -> String {
    let stroke = node_tone(&child.stroke, types);
    let radius = NODE_CORNER_RADIUS * CHILD_CORNER_SHARE;
    let mut parts = vec![format!(
        r#"<path d="{}" class="ch-{} s-{stroke}{}{}{}" stroke="currentcolor" stroke-width="{}" stroke-opacity="{}"/>"#,
        smooth_rect_short(children.x, child.y, children.width, child.height, radius),
        escape(&child.tone),
        child.line.unwrap_or_default().class(),
        child.node_type.as_deref().map(|kind| css_class(kind, types)).unwrap_or_default(),
        type_list(&child.lineage),
        number(CHILD_BORDER_WIDTH),
        number(CHILD_BORDER_OPACITY)
    )];
    if let Some(corner) = &child.corner {
        // As the corner of a node: `auto` in the colour of the border, `empty` in the colour of the canvas.
        let paint = match corner.as_str() {
            "auto" => format!(r#"class="t-{stroke}""#),
            "empty" => r#"class="c-canvas""#.to_string(),
            color => format!(r#"fill="{}""#, escape(color)),
        };
        let vertex = [children.x + children.width, child.y + child.height];
        parts.push(corner_paths(vertex, [radius, CHILD_BORDER_WIDTH], children.corner, &paint, stroke));
    }
    if let Some(child_type) = &child.node_type {
        parts.push(render_type_mark_sized(child_type, types, children.mark_x, child.mark_y, children.mark));
    }
    if let Some(icon) = &child.icon {
        parts.push(render_icon_sized(icon, icons, children.icon_x, child.mark_y, children.mark));
    }
    parts.push(format!(
        r#"<text x="{}" y="{}" class="t-primary" font-size="{}" font-weight="{CHILD_NAME_WEIGHT}">{}</text>"#,
        number(child.text_x),
        number(child.name.y),
        number(child.name.size),
        escape(&child.name.text)
    ));
    if let Some(description) = &child.description {
        parts.push(format!(
            r#"<text x="{}" y="{}" class="t-muted" font-size="{}">{}</text>"#,
            number(child.text_x),
            number(description.y),
            number(description.size),
            escape(&description.text)
        ));
    }
    match &child.hint {
        Some(hint) => format!("<g{}>{}</g>", hint_attribute(Some(hint)), parts.join("")),
        None => parts.join(""),
    }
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
    let extent = corner_extent(NODE_CORNER_RADIUS, node.width, node.height);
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

/// How far the volume of a node reaches past its face as it is drawn, `[right, down]`, pixels.
pub(crate) fn volume_reach(volume: Volume, settings: &RenderSettings) -> [f64; 2] {
    Body::of(volume, settings).reach()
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
            let extent = corner_extent(NODE_CORNER_RADIUS, width, height);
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

/// `shadow` — the element that casts the shadow of the node goes first in its group: under the trunk and the box.
/// `lit` — the inset of the light line of a lit face: the face is lit over its fill, border and corner, under its
/// picture and texts; `None` — a plain face. `volume` — the volume under the face, over the trunk.
#[allow(clippy::too_many_arguments)]
fn render_node(node: &NodeGeometry, frames: &[FrameGeometry], icons: &IconFolder, types: &NodeTypes, corner_cut: f64, trunk: Option<String>, shadow: bool, lit: Option<f64>, volume: Body) -> String {
    // A node of a dashed or dotted border is one that is not there yet: no shadow, no light.
    let real = node.line == LineStyle::Solid;
    let (shadow, lit) = (shadow && real, lit.filter(|_| real));
    // The text is centred in the node; beside a picture it starts one pad after the picture.
    let [content_x, content_y, content_width, _] = node.content_box();
    let (text_x, anchor) = match &node.picture {
        Some(picture) => (number(picture.x + picture.size + text::NODE_PICTURE_PAD), ""),
        None => (number(content_x + content_width / 2.0), r#" text-anchor="middle""#),
    };
    let shaped = outline_parts(node);
    // A shape keeps the tile, the cut corner and the lit line of a box off its outline: they follow none.
    let volume = match (&shaped, volume) {
        (Some(_), Body::Tile(_)) => Body::Flat,
        (_, volume) => volume,
    };
    // Name and description lines form one block centred in the space above the technology, in the whole height when
    // there is none; without a description the name sits slightly below the middle.
    let description_lines: Vec<&str> = node
        .description
        .as_ref()
        .map(|description| description.text.lines().collect())
        .unwrap_or_default();
    let step = text::NODE_DESCRIPTION_LINE_STEP;
    let name_lines: Vec<&str> = node.name.text.lines().collect();
    let TextPlaces { texts_y, top_height, name_step, name_height, block_top, name_y } = text_places(node);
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
    let tone = node_tone(&node.node_type, types);
    let face = match &shaped {
        Some(shaped) => shaped.body.clone(),
        None => smooth_rect(node.x, node.y, node.width, node.height, NODE_CORNER_RADIUS),
    };
    let mut parts: Vec<String> = Vec::new();
    parts.extend(match &shaped {
        Some(shaped) => render_shaped_volume(shaped, tone, volume),
        None => render_volume(node, tone, volume),
    });
    parts.extend([
        format!(r#"<path d="{face}" class="c-mask"/>"#),
        format!(
            r#"<path d="{face}" class="{}{}{}" stroke-width="{}"/>"#,
            fill_class(&node.node_type, types),
            node.line.class(),
            outline_class(&node.node_type, types),
            number(NODE_BORDER_WIDTH)
        ),
    ]);
    if let Some(shaped) = &shaped {
        parts.extend(shaped.parts.iter().map(|(paint, d)| match paint {
            Paint::Mark => format!(r#"<path d="{d}" class="shape-mark s-{tone}"/>"#),
            _ => format!(r#"<path d="{d}" class="{} shape-line{}" stroke-width="{}"/>"#, fill_class(&node.node_type, types), node.line.class(), number(NODE_BORDER_WIDTH)),
        }));
    }
    if let (Some(corner), None) = (&node.corner, &shaped) {
        parts.push(render_corner(node, corner, corner_cut, types));
    }
    if let Some(inset) = lit {
        parts.push(match &shaped {
            Some(shaped) => format!(r#"<path d="{}" fill="url(#lit-{tone})" class="lit"/>"#, shaped.body),
            None => render_lit(node, inset, types),
        });
    }
    // The picture stands in for the small type icon; a figure has neither; a shape shows it only when an author named it.
    if !node.is_figure() {
        match &node.picture {
            Some(picture) => parts.push(render_picture(picture, icons, text::NODE_PICTURE_INSET)),
            None if types.get(&node.node_type).is_none_or(|style| style.shows_type_mark(shaped.is_some())) => {
                parts.push(render_type_mark(&node.node_type, types, content_x + NODE_MARK_INSET, content_y + NODE_MARK_INSET))
            }
            None => {}
        }
    }
    if let Some(icon) = &node.icon {
        parts.push(render_icon(
            icon,
            icons,
            content_x + content_width - ICON_SIZE - NODE_MARK_INSET,
            content_y + NODE_MARK_INSET,
        ));
    }
    if node.is_figure() {
        parts.extend(figure_name(node));
    }
    for (index, line) in name_lines.iter().enumerate().filter(|_| !node.is_figure()) {
        parts.push(format!(
            r#"<text x="{text_x}" y="{}" class="t-primary" font-size="{}" font-weight="{NAME_WEIGHT}"{anchor}>{}</text>"#,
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
            number(texts_y + top_height - 8.0),
            accent_class(&node.node_type, types),
            number(technology.size),
            escape(&technology.text)
        ));
    }
    if let Some(table) = &node.table {
        parts.push(render_table(node, table, types));
    }
    // A child with a link is a link of its own beside the body of its node, never inside the node's link.
    let mut linked: Vec<String> = Vec::new();
    if let Some(children) = &node.children {
        for child in &children.items {
            let markup = render_child(child, children, icons, types);
            match &child.href {
                Some(href) => linked.push(wrap_in_link(Some(href), markup)),
                None => parts.push(markup),
            }
        }
    }
    if let Some(tags) = &node.tags {
        parts.push(render_plates(tags, icons));
    }
    let body = parts.join("\n    ");
    // A participant of a sequence shows its hint over its head only: its trunk runs through the whole picture. A
    // figure of no text shows its name under the pointer, unless it has a hint of its own.
    let unnamed = node.shape.as_ref().is_some_and(|shaped| shaped.shape.text == TextPlace::None);
    let named = node.name.text.replace('\n', " ");
    let hint = node.hint.as_deref().or(unnamed.then_some(named.as_str())).filter(|_| trunk.is_none());
    let (body, link) = match (trunk, linked.is_empty()) {
        (Some(trunk), _) => {
            let head = match node.hint.as_deref() {
                Some(text) => format!("<g{}>{body}</g>", hint_attribute(Some(text))),
                None => body,
            };
            (format!("{trunk}\n    {}", wrap_in_link(node.href.as_deref(), head)), None)
        }
        (None, false) => (wrap_in_link(node.href.as_deref(), body), None),
        (None, true) => (body, node.href.as_deref()),
    };
    let body = in_css_group(std::iter::once(body).chain(linked).collect::<Vec<_>>().join("\n    "), &node.node_type, types);
    let body = match (shadow, &shaped) {
        (true, Some(shaped)) => format!("{}\n    {body}", render_shaped_shadow(shaped, volume)),
        (true, None) => format!("{}\n    {body}", render_shadow(node, volume)),
        (false, _) => body,
    };
    node_group(node, &frames_around(node, frames), &title, &body, link, hint)
}

/// The styles of the parts of an outline: a line stroked in the colour of its type, a mark filled with it.
const SHAPE_PARTS_CSS: &str = "svg .shape-line { fill: none; }\nsvg .shape-mark { fill: currentcolor; stroke: none; }\n";
/// The classes of the parts of an outline that `SHAPE_PARTS_CSS` styles.
const SHAPE_PART_CLASSES: [&str; 2] = ["shape-line", "shape-mark"];

/// The swatch of a shaped look in the legend: the outline in a box of `reference` — a node in the proportion of a
/// swatch —, scaled into the swatch, its strokes as wide as the border of a swatch at any scale.
fn shaped_swatch(shape: &crate::shapes::Shape, item: &crate::picture::LegendItemGeometry, style: &crate::settings::NodeTypeStyle, reference: [f64; 2], types: &NodeTypes) -> String {
    let Some(outline) = &shape.outline else { return String::new() };
    // A figure keeps its proportions: drawn in a square as high as the reference, in the middle of the swatch.
    let reference = if shape.text.is_figure() { [reference[1]; 2] } else { reference };
    let scale = (text::LEGEND_SWATCH_WIDTH / reference[0]).min(text::LEGEND_SWATCH_HEIGHT / reference[1]);
    let inset = (text::LEGEND_SWATCH_WIDTH - reference[0] * scale) / 2.0;
    let tone = node_tone(&item.node_type, types);
    let line = style.look.line.unwrap_or_default().class();
    let drawn = outline.drawn([0.0, 0.0, reference[0], reference[1]]);
    let body: String = drawn.iter().filter(|(paint, _)| *paint == Paint::Body).map(|(_, d)| d.as_str()).collect();
    let mut parts = vec![format!(
        r#"<path d="{body}" class="{}{line}{}" stroke-width="{}" vector-effect="non-scaling-stroke"/>"#,
        fill_class(&item.node_type, types),
        outline_class(&item.node_type, types),
        number(LEGEND_SWATCH_BORDER)
    )];
    parts.extend(drawn.iter().filter(|(paint, _)| *paint != Paint::Body).map(|(paint, d)| match paint {
        Paint::Mark => format!(r#"<path d="{d}" class="shape-mark s-{tone}"/>"#),
        _ => format!(r#"<path d="{d}" class="{} shape-line{line}" stroke-width="{}" vector-effect="non-scaling-stroke"/>"#, fill_class(&item.node_type, types), number(LEGEND_SWATCH_BORDER)),
    }));
    format!(
        r#"<g transform="translate({} {}) scale({})">{}</g>"#,
        number(item.x + inset),
        number(item.baseline - text::LEGEND_SWATCH_RISE),
        scale4(scale),
        parts.concat()
    )
}

/// The outline of a shaped node as it is drawn: its body as the data of one path — the parts of the body one after
/// another, so their fill is one —, its lines and marks, and the outline itself with its box, for the cards of a stack.
struct ShapedFace<'a> {
    body: String,
    parts: Vec<(Paint, String)>,
    outline: &'a Outline,
    area: [f64; 4],
}

impl ShapedFace<'_> {
    /// The body moved by `by` pixels right and down.
    fn body_moved(&self, by: f64) -> String {
        let [x, y, width, height] = self.area;
        self.outline.drawn([x + by, y + by, width, height]).into_iter().filter(|(paint, _)| *paint == Paint::Body).map(|(_, d)| d).collect()
    }
}

/// The face of a shaped node; None — a node of the box. A figure of the box is the box's rounded rectangle at the
/// size of a figure.
fn outline_parts(node: &NodeGeometry) -> Option<ShapedFace<'_>> {
    let shaped = node.shape.as_ref()?;
    let outline = shaped.shape.outline.as_deref()?;
    let drawn = outline.drawn(shaped.outline);
    let body = drawn.iter().filter(|(paint, _)| *paint == Paint::Body).map(|(_, d)| d.as_str()).collect();
    let parts = drawn.into_iter().filter(|(paint, _)| *paint != Paint::Body).collect();
    Some(ShapedFace { body, parts, outline, area: shaped.outline })
}

/// The cards of a stack behind a shaped face: its outline moved down and right; no tile follows an outline.
fn render_shaped_volume(face: &ShapedFace, tone: &str, body: Body) -> Option<String> {
    match body {
        Body::Stack(step) => Some(
            [(2.0, 'f'), (1.0, 'n')]
                .map(|(cards, card)| format!(r#"<path d="{}" class="v-card v{card}-{tone} s-{tone}"/>"#, face.body_moved(cards * step)))
                .join(""),
        ),
        _ => None,
    }
}

/// The shadow of a shaped node: its outline, and the outlines of the cards of its stack, under the blur.
fn render_shaped_shadow(face: &ShapedFace, volume: Body) -> String {
    match volume {
        Body::Stack(step) => format!(
            r#"<g class="node-shadow"><path d="{}"/><path d="{}"/><path d="{}"/></g>"#,
            face.body,
            face.body_moved(step),
            face.body_moved(2.0 * step)
        ),
        _ => format!(r#"<path d="{}" class="node-shadow"/>"#, face.body),
    }
}

/// The box of the name of a figure with its text beside it, as `figure_name` draws it: from the figure's right to
/// the side of its node, from the top of its first line to the middle line less the gap. None — no name beside.
pub(crate) fn figure_name_box(node: &NodeGeometry) -> Option<Area> {
    let shaped = node.shape.as_ref().filter(|shaped| shaped.shape.text == TextPlace::Beside)?;
    let [fx, _, side, _] = shaped.outline;
    let lines = node.name.text.lines().count() as f64;
    let step = node.name.size + text::NODE_NAME_LINE_GAP;
    let bottom = node.y + node.height / 2.0 - crate::drawing::geometry::FIGURE_TEXT_GAP;
    Some([fx + side + crate::drawing::geometry::FIGURE_TEXT_GAP, bottom - node.name.size - (lines - 1.0) * step, node.x + node.width, bottom])
}

/// The name of a figure with its text beside it: right of the figure, its last line above the middle line of the
/// node, so no line into the middle of a side runs through it.
fn figure_name(node: &NodeGeometry) -> Vec<String> {
    let Some(shaped) = node.shape.as_ref().filter(|shaped| shaped.shape.text == TextPlace::Beside) else { return Vec::new() };
    let [fx, _, side, _] = shaped.outline;
    let left = fx + side + crate::drawing::geometry::FIGURE_TEXT_GAP;
    let lines: Vec<&str> = node.name.text.lines().collect();
    let step = node.name.size + text::NODE_NAME_LINE_GAP;
    let last = node.y + node.height / 2.0 - crate::drawing::geometry::FIGURE_TEXT_GAP;
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            format!(
                r#"<text x="{}" y="{}" class="t-primary" font-size="{}" font-weight="{NAME_WEIGHT}">{}</text>"#,
                number(left),
                number(last - (lines.len() - 1 - index) as f64 * step),
                number(node.name.size),
                escape(line)
            )
        })
        .collect()
}

/// Where the texts of a node stand: the top and the height of the room they stand in; the step and the height of
/// the lines of its name; the top of the block of its name and description, and the baseline of its first name line.
pub(crate) struct TextPlaces {
    pub(crate) texts_y: f64,
    pub(crate) top_height: f64,
    pub(crate) name_step: f64,
    pub(crate) name_height: f64,
    pub(crate) block_top: f64,
    pub(crate) name_y: f64,
}

/// The places of the texts of a node. Name and description lines form one block centred in the space above the
/// technology, in the whole height when there is none; without a description the name sits slightly below the middle.
pub(crate) fn text_places(node: &NodeGeometry) -> TextPlaces {
    let description_lines = node.description.as_ref().map_or(0, |description| description.text.lines().count());
    let step = text::NODE_DESCRIPTION_LINE_STEP;
    let name_lines = node.name.text.lines().count();
    let name_step = node.name.size + text::NODE_NAME_LINE_GAP;
    let name_height = node.name.size + (name_lines as f64 - 1.0) * name_step;
    // The texts of a node with a table or children stand in its top block, as in a node that high; those of a plain
    // node in a grown slot, in the room of the model's slot centred in it.
    let top_height = node
        .table
        .as_ref()
        .map(|table| table.top_height)
        .or(node.children.as_ref().map(|children| children.top_height))
        .or(node.tags.as_ref().map(|tags| tags.top_height))
        .unwrap_or(node.height);
    let (texts_y, top_height) = node.text_room.map_or((node.y, top_height), |[top, height]| (top, height));
    let below = match &node.technology {
        None => text::NODE_TABLE_TOP_ROOM,
        Some(_) => text::NODE_TECHNOLOGY_ROOM,
    };
    let (area_top, area_bottom) = (texts_y + 4.0, texts_y + top_height - below);
    let block_height = name_height + 4.0 + description_lines as f64 * step;
    let block_top = area_top + (area_bottom - area_top - block_height) / 2.0;
    let name_y = if description_lines == 0 {
        texts_y + top_height / 2.0 + 4.0 - (name_height - node.name.size) / 2.0
    } else {
        block_top + node.name.size * 0.8
    };
    TextPlaces { texts_y, top_height, name_step, name_height, block_top, name_y }
}

/// The group of a node: what the hover script finds it by, the numbers of the frames it lies in, its texts for a
/// screen reader, its body; in a link when `link` is given; the hint over all of it when `hint` is given.
fn node_group(node: &NodeGeometry, frames: &str, title: &[String], body: &str, link: Option<&str>, hint: Option<&str>) -> String {
    // The tags a node carries, for the hover of a tag: none on a node without them.
    let tags = node
        .tags
        .as_ref()
        .map(|tags| format!(r#" data-node-tags="{}""#, escape(&tags.plates.iter().map(|plate| plate.tag.as_str()).collect::<Vec<_>>().join(" "))))
        .unwrap_or_default();
    // The types of its children, for the hover of a type in the legend: none on a node without typed children.
    let mut kinds: Vec<&str> = node.children.iter().flat_map(|children| &children.items).filter_map(|child| child.node_type.as_deref()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let kinds = match kinds.is_empty() {
        true => String::new(),
        false => format!(r#" data-node-child-kinds="{}""#, escape(&kinds.join(" "))),
    };
    // A shaped node draws its outline inside its box: the box, for whoever reads the picture by its boxes.
    let boxed = match &node.shape {
        Some(_) => format!(r#" data-box="{} {} {} {}""#, number(node.x), number(node.y), number(node.width), number(node.height)),
        None => String::new(),
    };
    let group = format!(
        "<g id=\"node-{id}\"{} data-node-id=\"{id}\" data-node-label=\"{}\" data-node-kind=\"{}\"{tags}{kinds}{boxed} data-node-frames=\"{}\" aria-label=\"{}\"{}{} tabindex=\"0\">\n    {}\n  </g>",
        type_classes(&node.lineage),
        escape(&node.name.text.replace('\n', " ")),
        escape(&node.node_type),
        frames,
        escape(&title.join(" · ")),
        has_link(node.href.as_deref()),
        hint_attribute(hint),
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
        GanttShape::Diamond => (format!(r#" font-weight="{NAME_WEIGHT}""#), MILESTONE_LINE),
        GanttShape::Bar { .. } => (String::new(), BAR_LINE),
    };
    let class = match item.place {
        LabelPlace::Inside => format!(r#"class="g-label"{weight}"#),
        _ => format!(r#"class="g-label g-halo-{tint}"{weight}"#),
    };
    let mut parts = vec![
        format!(r#"<path d="{shape}" class="c-mask"/>"#),
        format!(
            r#"<path d="{shape}" class="{}{}{}" stroke-width="{}"/>"#,
            fill_class(&node.node_type, types),
            node.line.class(),
            outline_class(&node.node_type, types),
            number(line)
        ),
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
    // A hint takes the whole box of a label beside the shape, not its letters alone.
    if node.hint.is_some() && item.place != LabelPlace::Inside {
        parts.push(catching_rect(&item.label));
    }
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
    node_group(node, &bands, &title, &in_css_group(parts.join("\n    "), &node.node_type, types), node.href.as_deref(), node.hint.as_deref())
}

/// A plate under a text of a Gantt chart, `PLATE_PAD` wider than its box on every side, in the colour of `class`.
fn gantt_plate(x: f64, y: f64, width: f64, height: f64, class: &str) -> String {
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" class="{class}"/>"#,
        number(x - PLATE_PAD),
        number(y - PLATE_PAD),
        number(width + 2.0 * PLATE_PAD),
        number(height + 2.0 * PLATE_PAD)
    )
}

/// The margin of the plate of a text of a Gantt chart around its letters: half the halo it backs, a 3-pixel stroke.
const PLATE_PAD: f64 = 1.5;

/// A box that is not seen and catches the pointer: the room of a label whose hint is shown over all of it.
fn catching_rect(text_box: &TextBoxGeometry) -> String {
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none" pointer-events="all"/>"#,
        number(text_box.x),
        number(text_box.y),
        number(text_box.width),
        number(text_box.height)
    )
}

/// The label of a group of a Gantt chart: as the name of a node, its description as the description of a node.
fn group_look() -> String {
    format!(r#"class="t-primary" font-weight="{NAME_WEIGHT}""#)
}
/// The stroke of the diamond of a milestone; its label takes `NAME_WEIGHT`: a stage of the project stands out.
pub(crate) const MILESTONE_LINE: f64 = 2.0;
/// The stroke of a bar of a Gantt chart: thinner than that of a node, as the bar is.
pub(crate) const BAR_LINE: f64 = 1.0;
/// The baseline of a line of text below its middle, in its font size.
pub(crate) const BASELINE_DROP: f64 = 0.35;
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
    let period_labels: Vec<String> = gantt
        .periods
        .iter()
        .map(|period| {
            format!(
                r#"<text x="{}" y="{}" class="g-period" font-size="{}" text-anchor="middle">{}</text>"#,
                number(period.x + period.width / 2.0),
                number(top + gantt.header_height / 2.0 + gantt.font * BASELINE_DROP),
                number(gantt.font),
                escape(&period.label)
            )
        })
        .collect();
    for band in &gantt.bands {
        let hint = hint_attribute(band.hint.as_deref());
        let title = |text: String| format!(r#"<g data-frame-title="{}"{hint}>{text}</g>"#, escape(band.container.as_deref().unwrap_or("")));
        let Some(label) = &band.label else {
            parts.push(title(String::new()));
            continue;
        };
        let text = match band.turned {
            true => {
                let (x, y) = (label.x + label.width / 2.0 + label.size * BASELINE_DROP, label.y + label.height / 2.0);
                format!(
                    r#"<text x="{x}" y="{y}" {} font-size="{}" text-anchor="middle" transform="rotate(-90 {x} {y})">{}</text>"#,
                    group_look(),
                    number(label.size),
                    escape(&band.lines.join(" ")),
                    x = number(x),
                    y = number(y)
                )
            }
            false => gantt_text(label, &band.lines, gantt.group_line_step, &group_look()).join(""),
        };
        let description = band.description.as_ref().map_or(Vec::new(), |about| gantt_text(about, &band.description_lines, gantt.line_step, r#"class="t-muted""#));
        let picture = band.picture.as_ref().map(|picture| render_picture(picture, icons, text::NODE_PICTURE_INSET)).unwrap_or_default();
        // A hint takes the whole label with its description, not its letters alone.
        let room = match band.hint {
            Some(_) => {
                let boxes = std::iter::once(label).chain(&band.description);
                let [left, top, right, bottom] = boxes.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |[left, top, right, bottom], part| {
                    [left.min(part.x), top.min(part.y), right.max(part.x + part.width), bottom.max(part.y + part.height)]
                });
                catching_rect(&TextBoxGeometry { x: left, y: top, width: right - left, height: bottom - top, size: label.size })
            }
            None => String::new(),
        };
        parts.push(wrap_in_link(band.href.as_deref(), title(picture + &text + &description.join("") + &room)));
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
        None if gantt.today_fixed => {
            parts.extend(period_labels);
            return layer("Gantt chart", parts);
        }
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
    // The texts the line may cross — the script moves it to the reader's day — stand on plates over it, under the
    // shadows of the bars: a period's label on the page, a label beside its shape on its band. The line never shows
    // between their letters.
    for period in &gantt.periods {
        let (middle, width) = (period.x + period.width / 2.0, crate::text::text_width(&period.label, gantt.font));
        parts.push(gantt_plate(middle - width / 2.0, top + (gantt.header_height - gantt.line_step) / 2.0, width, gantt.line_step, "c-canvas"));
    }
    for item in gantt.items.iter().filter(|item| item.place != LabelPlace::Inside) {
        let middle = item.label.y + item.label.height / 2.0;
        let tint = gantt.bands.iter().find(|band| !band.turned && band.y <= middle && middle <= band.y + band.height).map_or(0, |band| band.tint);
        let width = item.lines.iter().map(|line| crate::text::text_width(line, item.label.size)).fold(0.0, f64::max);
        parts.push(gantt_plate(item.label.x, item.label.y, width, item.label.height, &format!("g-plate-{tint}")));
    }
    parts.extend(period_labels);
    layer("Gantt chart", parts)
}

/// A frame without a type is neutral. A typed frame takes the stroke of its type and the type's node fill made
/// paler by `fill_opacity`: nested frames add up, so the nesting stays visible. Nodes are not affected: each has
/// an opaque plate under its own fill. A block of steps of a sequence is the same frame; it names its steps: the
/// hover of blocks lights it by them. `outline` — the width and the opacity of its border.
fn render_frame(frame: &FrameGeometry, types: &NodeTypes, fill_opacity: f64, square: [bool; 4], lost: [bool; 4], outline: FrameOutline) -> String {
    // A cell of a table is not seen: the table draws its borders. Its path keeps the hover of its nodes, and carries
    // the hint of an area over its empty space.
    if frame.cell {
        let hint = frame.hint.as_deref().map_or(String::new(), |hint| format!(r#" pointer-events="all"{}"#, hint_attribute(Some(hint))));
        return format!(
            r#"<path data-frame-id="{}" d="{}" class="grid-cell{}"{hint}/>"#,
            escape(&frame.id),
            short_path(&[('M', &[frame.x, frame.y]), ('h', &[frame.width]), ('v', &[frame.height]), ('h', &[-frame.width]), ('z', &[])]),
            type_list(&frame.lineage)
        );
    }
    let kind = frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind));
    let colors = match kind {
        Some(kind) => format!(r#"c-{kind}{}{}{}" fill-opacity="{}"#, frame.line.class(), css_class(kind, types), type_list(&frame.lineage), number(fill_opacity)),
        None if frame.band => format!("grid-band{}{}", frame.line.class(), type_list(&frame.lineage)),
        None => format!("c-region{}{}", frame.line.class(), type_list(&frame.lineage)),
    };
    let steps = match frame.steps.is_empty() {
        true => String::new(),
        false => format!(r#" data-frame-steps="{}""#, escape(&serde_json::to_string(&frame.steps).unwrap_or_default())),
    };
    // A shaped frame draws its outline over the whole frame: its body as the frame, its lines and marks over it.
    let drawn = frame.shape.as_ref().and_then(|shape| shape.outline.as_ref()).map(|outline| outline.drawn([frame.x, frame.y, frame.width, frame.height]));
    let shape = match &drawn {
        Some(drawn) => drawn.iter().filter(|(paint, _)| *paint == Paint::Body).map(|(_, d)| d.as_str()).collect(),
        None => smooth_rect_corners(frame.x, frame.y, frame.width, frame.height, FRAME_CORNER_RADIUS, square),
    };
    let tone = kind.unwrap_or("muted");
    let parts: String = drawn
        .iter()
        .flatten()
        .filter(|(paint, _)| *paint != Paint::Body)
        .map(|(paint, d)| match paint {
            Paint::Mark => format!(r#"<path d="{d}" class="shape-mark s-{tone}"/>"#),
            _ => format!(r#"<path d="{d}" class="{} shape-line{}" {}/>"#, kind.map_or("c-region".to_string(), |kind| format!("c-{kind}")), frame.line.class(), outline.attributes()),
        })
        .collect();
    // The hint of a frame lies on its face: under the nodes, the face is its own empty area. A block of steps holds
    // its steps in its area: its hint lies on a line along its border that is not seen and catches the pointer.
    let (steps, border) = match (frame.steps.is_empty(), frame.hint.as_deref()) {
        (true, hint) => (steps + &hint_attribute(hint), String::new()),
        (false, None) => (steps, String::new()),
        (false, Some(hint)) => (
            steps,
            format!(
                r#"<path data-frame-border="{}"{} d="{shape}" fill="none" stroke="transparent" stroke-width="{BORDER_HIT_WIDTH}" pointer-events="stroke"/>"#,
                escape(&frame.id),
                hint_attribute(Some(hint))
            ),
        ),
    };
    if lost == [false; 4] {
        return format!(r#"<path data-frame-id="{}"{steps} d="{shape}" class="{colors}" {}/>{parts}{border}"#, escape(&frame.id), outline.attributes());
    }
    // A band that shares a side with its neighbour: its fill, then its outline without that side, lit with the frame;
    // the shared side is drawn apart (`band_dividers`).
    let line = match kind {
        Some(kind) => format!(r#"s-{kind}{}" stroke="currentColor" fill="none"#, frame.line.class()),
        None => format!("grid-line{}", frame.line.class()),
    };
    format!(
        r#"<path data-frame-id="{id}"{steps} d="{shape}" class="{colors}" stroke-width="0"/><path data-frame-outline="{id}" d="{}" class="{line}" {}/>{border}"#,
        outline_without(frame, square, lost),
        outline.attributes(),
        id = escape(&frame.id),
    )
}

/// The table of a grid, under the frames inside its cells: the outer border with the rounded corners and the pale
/// fill of a frame; the pale fills of the typed rows and columns, at the opacity of a typed frame and with no stroke
/// — attributes, not styles, so a table without them carries the same styles —; the lines between
/// the rows and the columns in the line of the grid; the borders of the title strips, solid; a title cell per row and
/// column, laid out as the head of a node, and the title of every area, drawn as they are. A title cell and a tint name the frames of their cells: the hover of the
/// grid lights them when one of those is bright.
fn render_grid(grid: &GridGeometry, types: &NodeTypes, icons: &IconFolder, fill_opacity: f64) -> Vec<String> {
    // One path per line style, in the order the styles first come.
    let lines = |segments: &[GridLine], class: &str| -> Vec<String> {
        let mut styles: Vec<LineStyle> = Vec::new();
        for segment in segments {
            if !styles.contains(&segment.line) {
                styles.push(segment.line);
            }
        }
        styles
            .into_iter()
            .map(|style| {
                let steps: String = segments
                    .iter()
                    .filter(|segment| segment.line == style)
                    .map(|segment| {
                        let [from, to] = segment.points;
                        match from[1] == to[1] {
                            true => format!("M {} {} H {}", number(from[0]), number(from[1]), number(to[0])),
                            false => format!("M {} {} V {}", number(from[0]), number(from[1]), number(to[1])),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                format!(r#"<path d="{steps}" class="{class}{}" stroke-width="{}"/>"#, style.class(), number(grid.stroke))
            })
            .collect()
    };
    let mut parts = vec![format!(
        r#"<path d="{}" class="grid-band" stroke-width="{}"/>"#,
        smooth_rect(grid.x, grid.y, grid.width, grid.height, FRAME_CORNER_RADIUS),
        number(grid.stroke)
    )];
    parts.extend(grid.tints.iter().filter(|tint| types.contains_key(&tint.band_type)).map(|tint| {
        format!(
            r#"<path data-grid-cells="{}" d="{}" class="c-{}" fill-opacity="{}" stroke-width="0"/>"#,
            frame_places(&tint.cells),
            smooth_rect_corners(tint.x, tint.y, tint.width, tint.height, FRAME_CORNER_RADIUS, tint.rounded.map(|rounded| !rounded)),
            tint.band_type,
            number(fill_opacity)
        )
    }));
    parts.extend(lines(&grid.separators, "grid-separator"));
    parts.extend(lines(&grid.rules, "grid-rule"));
    parts.extend(grid.titles.iter().chain(&grid.areas).map(|title| render_band_title(title, types, icons)));
    parts
}

/// The places of the frames of the cells of a band, as a title cell and a tint name them.
fn frame_places(cells: &[usize]) -> String {
    cells.iter().map(|cell| cell.to_string()).collect::<Vec<_>>().join(" ")
}

/// The title cell of a row or a column, as the head of a node: the picture on the left; beside it, on the first line,
/// the type mark of a typed band and the number plate before the text, as a frame title draws them, the lines of the
/// title one under another from the top of the text block, and the description under them, muted.
fn render_band_title(title: &BandTitleGeometry, types: &NodeTypes, icons: &IconFolder) -> String {
    let block = &title.text;
    let baseline = |line: usize| block.y + block.size * (crate::sizes::TITLE_LINE_BOX / 2.0 + BASELINE_DROP) + line as f64 * title.line_step;
    let kind = title.band_type.as_deref().filter(|kind| types.contains_key(*kind));
    // A title over its description has its lines centred on the middle of its text; else they start at its left, as
    // they do beside a picture, the head of a node.
    let centre = title.description.as_ref().filter(|_| title.picture.is_none()).map(|_| block.x + block.width / 2.0);
    // The picture stands for the icon of the type: a title with a picture has no icon, and keeps the type's colours.
    let marked = kind.filter(|_| title.picture.is_none());
    let indent = marked.map_or(0.0, |_| text::FRAME_TITLE_MARK_ADVANCE)
        + title.step.as_deref().map_or(0.0, |step| text::step_plate_width(step) + text::STEP_BADGE_TEXT_GAP);
    let start = |line: usize, text: &str| match centre {
        Some(centre) => centre - (text::text_width(text, block.size) + if line == 0 { indent } else { 0.0 }) / 2.0,
        None => block.x,
    };
    let first = start(0, title.lines.first().map_or("", String::as_str));
    let text_class = match kind {
        Some(kind) => format!("t-{kind}"),
        None => format!("t-{GRID_TYPE}"),
    };
    let (mark, shift) = match marked {
        Some(kind) => (
            render_type_mark_sized(
                kind,
                types,
                first,
                baseline(0) - text::FRAME_TITLE_CENTRE_EM * block.size - text::FRAME_TITLE_MARK_SIZE / 2.0,
                text::FRAME_TITLE_MARK_SIZE,
            ),
            text::FRAME_TITLE_MARK_ADVANCE,
        ),
        None => (String::new(), 0.0),
    };
    let mut left = first + shift;
    let plate = match &title.step {
        Some(step) => {
            let plate = band_plate(step, left, baseline(0), block.size, &text_class);
            left += text::step_plate_width(step) + text::STEP_BADGE_TEXT_GAP;
            plate
        }
        None => String::new(),
    };
    let texts: String = title
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            format!(
                r#"<text x="{}" y="{}" class="{text_class}" font-size="{}" font-weight="{NAME_WEIGHT}">{}</text>"#,
                number(if index == 0 { left } else { start(index, line) }),
                number(baseline(index)),
                number(block.size),
                escape(line)
            )
        })
        .collect();
    let description: String = title.description.as_ref().map_or(String::new(), |about| {
        let first = about.y + about.size * (crate::sizes::TITLE_LINE_BOX / 2.0 + BASELINE_DROP);
        let (x, anchor) = match centre {
            Some(centre) => (centre, r#" text-anchor="middle""#),
            None => (about.x, ""),
        };
        title
            .description_lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                format!(
                    r#"<text x="{}" y="{}" class="t-muted" font-size="{}"{anchor}>{}</text>"#,
                    number(x),
                    number(first + index as f64 * title.description_step),
                    number(about.size),
                    escape(line)
                )
            })
            .collect()
    });
    let picture = title.picture.as_ref().map_or(String::new(), |picture| render_picture(picture, icons, text::NODE_PICTURE_INSET));
    let group = format!(
        r#"<g{} data-grid-cells="{}" data-grid-title="{}"{}{}>{picture}{mark}{plate}{texts}{description}{}</g>"#,
        type_classes(&title.lineage),
        frame_places(&title.cells),
        escape(&title.id),
        has_link(title.href.as_deref()),
        hint_attribute(title.hint.as_deref()),
        // A link or a hint takes the whole cell of the title, not its letters alone.
        match title.href.is_some() || title.hint.is_some() {
            true => format!(
                r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none" pointer-events="all"/>"#,
                number(title.x),
                number(title.y),
                number(title.width),
                number(title.height)
            ),
            false => String::new(),
        }
    );
    wrap_in_link(title.href.as_deref(), group)
}

/// Label plate. With a background it masks what lies under the text; without one it is invisible and only
/// catches the cursor, so hover and links work over the same area either way. `page` — the plate takes the colour
/// of the page, not of the mask of a node: the plate of a sequence, which lies on the page or on blocks of steps.
pub(crate) fn render_plate(text_box: &TextBoxGeometry, background: bool, page: bool) -> String {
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

/// The colour of a plate that lies inside frames — blocks of steps of a sequence, frames of nodes: over the plate in
/// the colour of the page, the fill of every frame in `around` — outer frames first, as they are drawn — so the
/// plate has the colour of what surrounds it. A layer names its frame: the styles dim it with the frame, and the hover of
/// blocks lights it with the frame, so the plate keeps the colour of its surroundings under a hover too. An untyped
/// band of the grid and a cell of a table, whose table lies under it, give the fill of the grid.
fn plate_layers<'a>(text_box: &TextBoxGeometry, around: impl Iterator<Item = &'a FrameGeometry>, types: &NodeTypes, fill_opacity: f64) -> String {
    let layer = |frame: &FrameGeometry| {
        let colors = match frame.frame_type.as_deref().filter(|kind| types.contains_key(*kind)) {
            Some(kind) if !frame.cell => format!(r#"c-{kind}" fill-opacity="{}"#, number(fill_opacity)),
            _ if frame.band || frame.cell => "grid-fill".to_string(),
            _ => "c-region".to_string(),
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

/// The frames under a plate, outer first, as they are drawn: every frame that holds the whole plate inside the
/// inner edge of its border. A plate that touches or crosses the border of a frame takes the colour of what lies
/// around that frame — the lowest area it touches —, so a plate partly on the canvas has the colour of the canvas.
/// A cell of a table is not seen: it stands for the table under it, drawn before every frame, so it comes first.
fn plate_frames<'a>(frames: &'a [FrameGeometry], text_box: &TextBoxGeometry) -> Vec<&'a FrameGeometry> {
    let [x0, y0, x1, y1] = text_box.area();
    let inset = FRAME_BORDER_WIDTH / 2.0;
    let (cells, others): (Vec<&FrameGeometry>, Vec<&FrameGeometry>) = frames
        .iter()
        .filter(|frame| {
            frame.x + inset < x0
                && frame.y + inset < y0
                && frame.x + frame.width - inset > x1
                && frame.y + frame.height - inset > y1
        })
        .partition(|frame| frame.cell);
    cells.into_iter().chain(others).collect()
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
        None if frame.band => (format!("t-{GRID_TYPE}"), String::new(), 0.0),
        None => ("t-frame".to_string(), String::new(), 0.0),
    };
    let left = title.x + text::FRAME_TITLE_INSET + shift;
    let baseline = title.y + text::FRAME_TITLE_BASELINE;
    // A band of the grid whose title starts with a step number draws the number on a plate, as a relation label
    // does, and the rest of the title after it. The dot of the number is not drawn.
    let (plate, left, label) = match frame.step_badge.then(|| text::split_step(&frame.label)).flatten() {
        Some((step, rest)) => (band_plate(step, left, baseline, title.size, &text_class), left + text::step_plate_width(step) + text::STEP_BADGE_TEXT_GAP, rest),
        None => (String::new(), left, frame.label.as_str()),
    };
    let group = format!(
        r#"<g data-frame-title="{}"{}>{}{}{mark}{plate}<text x="{}" y="{}" class="{text_class}" font-size="{}" font-weight="{NAME_WEIGHT}">{}</text></g>"#,
        escape(&frame.id),
        has_link(frame.href.as_deref()),
        render_plate(title, background, layers.is_some()),
        layers.unwrap_or_default(),
        number(left),
        number(baseline),
        number(title.size),
        escape(label)
    );
    wrap_in_link(frame.href.as_deref(), group)
}

/// The pointer finds a trunk within this width.
const TRUNK_HIT_WIDTH: f64 = 10.0;

/// The pointer finds the border of a block of steps of a sequence within this width, for its hint.
const BORDER_HIT_WIDTH: f64 = 8.0;

/// Trunk of a node of a sequence: a line in the colour of the node's type, as strong as the model says, and over
/// it a wide line that is not seen and catches the pointer for the node. The steps that cross a trunk are drawn
/// above it and catch the pointer first. `plain` — the cursor of a node with a link stays plain on its trunk. The
/// line is solid and faint: it does not shimmer under the steps.
fn render_trunk(trunk: &TrunkGeometry, tone: &str, look: &SequenceSettings, plain: &str) -> String {
    let width = match look.trunk_width_pixels == 1.0 {
        true => String::new(),
        false => format!(r#" stroke-width="{}""#, number(look.trunk_width_pixels)),
    };
    let line = format!("M {} {} L {} {}", number(trunk.from[0]), number(trunk.from[1]), number(trunk.to[0]), number(trunk.to[1]));
    format!(
        r#"<path data-trunk-of="{}" d="{line}" class="s-{tone}{}" stroke="currentcolor"{width} stroke-opacity="{}" fill="none" pointer-events="none"/><path d="{line}" stroke="transparent" stroke-width="{TRUNK_HIT_WIDTH}" fill="none" pointer-events="stroke"{plain}/>"#,
        escape(&trunk.node),
        LineStyle::Solid.class(),
        number(look.trunk_opacity)
    )
}

/// Activation of a node of a sequence: a bar on its trunk in the colours of the node, over a plate that keeps
/// the trunk from showing through. It lies in the group of its node, as the trunk does, and catches the pointer
/// for the node.
fn render_bar(bar: &BarGeometry, fill: &str, plain: &str) -> String {
    let shape = format!(
        r#"x="{}" y="{}" width="{}" height="{}" rx="{}""#,
        number(bar.x),
        number(bar.y),
        number(bar.width),
        number(bar.height),
        number(BAR_CORNER_RADIUS)
    );
    format!(
        r#"<rect {shape} class="c-mask" pointer-events="none"/><rect data-bar-of="{}" {shape} class="{fill}" stroke-width="{}"{plain}/>"#,
        escape(&bar.node),
        number(BAR_BORDER_WIDTH)
    )
}

/// The corner radius and the border of an activation bar of a sequence, pixels.
pub(crate) const BAR_CORNER_RADIUS: f64 = 1.5;
pub(crate) const BAR_BORDER_WIDTH: f64 = 1.0;

/// The number plate of a band title: in the colour of the title, `class` its text class, and centred on the centre
/// line of a title of this font size, as the type mark is, so the plate does not sit low beside a larger text.
fn band_plate(step: &str, left: f64, baseline: f64, size: f64, class: &str) -> String {
    plate_at(step, left, baseline - text::FRAME_TITLE_CENTRE_EM * size, class)
}

/// A number plate whose middle lies on `middle`, its digits centred in it.
pub(crate) fn plate_at(step: &str, left: f64, middle: f64, class: &str) -> String {
    let plate = text::step_plate_width(step);
    format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" class="{class}"/><text x="{}" y="{}" class="step-number" font-size="{}" font-weight="{BOLD_WEIGHT}" text-anchor="middle">{}</text>"#,
        number(left),
        number(middle - text::STEP_PLATE_HEIGHT / 2.0),
        number(plate),
        number(text::STEP_PLATE_HEIGHT),
        number(text::STEP_PLATE_CORNER),
        number(left + plate / 2.0),
        number(middle + text::STEP_BADGE_RAISE_EM * text::STEP_BADGE_FONT),
        number(text::STEP_BADGE_FONT),
        escape(step)
    )
}

/// The swatch of a type in the legend: the radius of its corners and the width of its border.
pub(crate) const LEGEND_SWATCH_CORNER: f64 = 2.5;
pub(crate) const LEGEND_SWATCH_BORDER: f64 = 1.0;

/// The attribute of the caption of a group of legend marks that names every member of one kind; none for a group of one.
fn legend_names(attribute: &str, names: &[String]) -> String {
    match names.is_empty() {
        true => String::new(),
        false => format!(r#" {attribute}="{}""#, escape(&names.join(" "))),
    }
}

/// The legend: its title, a swatch and a label per type, then a plate and a meaning per tag. A tag item is found
/// by the hover by the tag's id, as a plate on a node is; the plate is drawn as on a node.
/// `sequence` — the look of a sequence, for its picture: it draws a band as a line, and so does its sample, and a
/// dashed sample takes the dash of its steps. None — the picture draws a band as a band.
fn render_legend(legend: &LegendGeometry, types: &NodeTypes, icons: &IconFolder, sequence: Option<&SequenceSettings>, reference: [f64; 2]) -> String {
    let bands = sequence.is_none();
    let mut items: Vec<String> = legend
        .items
        .iter()
        .map(|item| {
            let shape = types.get(&item.node_type).and_then(|style| style.shape()).filter(|shape| shape.outline.is_some());
            let swatch = match (item.swatch, shape) {
                // A shaped look: its outline drawn at the size of a node and scaled into the swatch, its lines as
                // thin as the border of a swatch.
                (true, Some(shape)) => shaped_swatch(&shape, item, &types[&item.node_type], reference, types),
                // The border of the type's boxes: the line its type gives them.
                (true, None) => format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" class="{}{}{}" stroke-width="{}"/>"#,
                    number(item.x),
                    number(item.baseline - text::LEGEND_SWATCH_RISE),
                    number(text::LEGEND_SWATCH_WIDTH),
                    number(text::LEGEND_SWATCH_HEIGHT),
                    number(LEGEND_SWATCH_CORNER),
                    fill_class(&item.node_type, types),
                    types.get(&item.node_type).and_then(|style| style.look.line).unwrap_or_default().class(),
                    outline_class(&item.node_type, types),
                    number(LEGEND_SWATCH_BORDER),
                ),
                (false, _) => String::new(),
            };
            let mut text_x = item.x + if item.swatch { text::LEGEND_SWATCH_WIDTH + text::LEGEND_SWATCH_GAP } else { 0.0 };
            // The sample of the type's line, with its heads, where the label would stand: the label moves after it.
            let look = types.get(&item.node_type).and_then(|style| LineLook::of(&item.node_type, style));
            let look = look.map(|look| if bands { look } else { LineLook { band: None, ..look } });
            let line = match (item.line, look) {
                (Some(length), Some(look)) if look.band.is_some() => {
                    let y = item.baseline - text::LEGEND_SWATCH_RISE + text::LEGEND_SWATCH_HEIGHT / 2.0;
                    let sample = legend_band(&look);
                    let edge = legend_band_edge([[text_x, y], [text_x + length, y]]);
                    text_x += length + text::LEGEND_SWATCH_GAP;
                    let line = types[&item.node_type].look.line.unwrap_or_default();
                    format!(r#"<g class="band">{}</g>"#, render_band_parts(&edge, &sample, "", band_classes(&look.kind, line), &Merged::default()).concat())
                }
                (Some(length), Some(look)) => {
                    let y = item.baseline - text::LEGEND_SWATCH_RISE + text::LEGEND_SWATCH_HEIGHT / 2.0;
                    let mut points = [[text_x, y], [text_x + length, y]];
                    cut_under_heads(&mut points, &look, 0.0);
                    text_x += length + text::LEGEND_SWATCH_GAP;
                    let dash = types[&item.node_type].look.line.unwrap_or_default();
                    format!(
                        r#"<path d="M{} {} H{}" class="l-{}{}{}" stroke-width="{}"{}{}/>"#,
                        number(points[0][0]),
                        number(y),
                        number(points[1][0]),
                        look.kind,
                        dash.class(),
                        outline_class(&item.node_type, types),
                        number(look.width),
                        sequence.map(|look| step_dash(dash, look)).unwrap_or_default(),
                        head_markers(&look)
                    )
                }
                _ => String::new(),
            };
            // A look that shares its label with the next mark shows its mark alone: the label follows the last and
            // names the types of every look of its group, for the hover to light them all.
            let label = match item.label.is_empty() {
                true => String::new(),
                false => format!(
                    r#"<text x="{}" y="{}" class="t-muted" font-size="{}" font-weight="{NAME_WEIGHT}"{}>{}</text>"#,
                    number(text_x),
                    number(item.baseline),
                    number(text::LEGEND_ITEM_FONT),
                    legend_names("data-legend-kinds", &item.kinds),
                    escape(&item.label)
                ),
            };
            let classes = types.get(&item.node_type).map(|style| type_classes(&style.lineage)).unwrap_or_default();
            format!(r#"<g{classes} data-legend-semantic-kind="{}">{swatch}{line}{label}</g>"#, escape(&item.node_type))
        })
        .collect();
    items.extend(legend.tags.iter().map(|item| {
        // The meaning of a group of marks names its tags and its types, for the hover to light them all.
        let meaning = match item.description.is_empty() {
            true => String::new(),
            false => format!(
                r#"<text x="{}" y="{}" class="t-muted" font-size="{}" font-weight="{NAME_WEIGHT}"{}{}>{}</text>"#,
                number(item.x),
                number(item.baseline),
                number(text::LEGEND_ITEM_FONT),
                legend_names("data-legend-tags", &item.tags),
                legend_names("data-legend-kinds", &item.kinds),
                escape(&item.description)
            ),
        };
        // One id for the item: the plate inside it carries none of its own.
        format!(r#"<g data-tag-id="{}">{}{meaning}</g>"#, escape(&item.plate.tag), plate_group(&item.plate, icons, ""))
    }));
    format!(
        "<g data-legend=\"\">\n    <text x=\"{}\" y=\"{}\" class=\"t-primary\" font-size=\"{}\" font-weight=\"{NAME_WEIGHT}\">{}</text>\n    {}\n  </g>",
        number(legend.x),
        number(legend.title_y),
        number(text::LEGEND_TITLE_FONT),
        escape(&legend.title),
        items.join("\n    ")
    )
}

/// The signature of the credit: `shadrenkov/genetic` in Clicker Script, one path in units of `credit_signature_em` to
/// the em, its origin the start of the text on its baseline, y down; its view box is the box of its points.
const CREDIT_SIGNATURE: &str = include_str!("../../assets/credit.svg");

/// The view box and the path of the credit's signature.
fn signature() -> Option<([f64; 4], &'static str)> {
    let view = CREDIT_SIGNATURE.split_once("viewBox=\"")?.1.split_once('"')?.0;
    let view: Vec<f64> = view.split_whitespace().filter_map(|value| value.parse().ok()).collect();
    let path = CREDIT_SIGNATURE.split_once(" d=\"")?.1.split_once('"')?.0;
    Some((view.try_into().ok()?, path))
}

/// The credit of a picture in its bottom-right corner — a mark and the signature, a path, in a link to the address of
/// the model whose title is the text of the model, in the colour `--credit` of the styles — and how far it grows the
/// canvas down. The signature ends on the right margin. It takes the last row of the
/// legend when it keeps `credit_gap_pixels` from the end of that row; else a line of its own under everything, its
/// baseline `credit_line_pixels` under the bottom of what is drawn, and the canvas grows by that line. None for an
/// empty text. The layout never sees it.
fn credit(geometry: &GeometryFile, settings: &RenderSettings) -> Option<(String, f64)> {
    let text = settings.credit_text.as_str();
    if text.is_empty() {
        return None;
    }
    let ([ink_left, ink_top, ink_width, ink_height], path) = signature()?;
    let [width, height] = geometry.view_box;
    let margin = settings.canvas_margin_pixels;
    // The scale as the markup writes it, so the ink ends on the margin at any size of the signature.
    let scale = scale4(settings.credit_signature_pixels / settings.credit_signature_em);
    let [mark, tall] = settings.credit_mark_pixels;
    let right = width - margin;
    // The origin of the signature: its ink ends on the margin.
    let start = right - (ink_left + ink_width) * scale;
    let left = start + ink_left * scale - settings.credit_mark_gap_pixels - mark;
    let row = geometry.legend.as_ref().filter(|legend| legend.end + settings.credit_gap_pixels <= left).map(|legend| {
        legend.items.iter().map(|item| item.baseline).chain(legend.tags.iter().map(|tag| tag.baseline)).fold(legend.title_y, f64::max)
    });
    let (baseline, grown) = match row {
        Some(baseline) => (baseline, 0.0),
        None => (height - margin + settings.credit_line_pixels, settings.credit_line_pixels),
    };
    // The mark, a double helix centred on the middle of the signature's ink: two strands that cross twice, from the
    // top corners down to the bottom ones, each passing the other side in the middle; a rung at the top, in the middle
    // and at the bottom, where they stand apart.
    let top = baseline + (ink_top + ink_height / 2.0) * scale - tall / 2.0;
    let (half, quarter) = (tall / 2.0, tall / 2.0 / 2.0);
    let [w, h, q] = [mark, half, quarter].map(number);
    let helix = format!(
        "M{} {}c0 {q} {w} {q} {w} {h}s-{w} {q}-{w} {h}h{w}c0-{q}-{w}-{q}-{w}-{h}s{w}-{q} {w}-{h}h-{w}m0 {h}h{w}",
        number(left),
        number(top)
    );
    // The signature is filled and traced by a pen as thin as the model says, so its hairlines hold at a small size;
    // a path draws the same in every renderer. The title names the credit for a reader and for search.
    let body = format!(
        r#"<title>{}</title><path d="{helix}" fill="none" stroke="currentColor" stroke-width="{}"/><path transform="matrix({} 0 0 {} {} {})" stroke="currentColor" stroke-width="{}" d="{path}"/>"#,
        escape(text),
        number(settings.credit_mark_stroke_pixels),
        number4(scale),
        number4(scale),
        number(start),
        number(baseline),
        number(settings.credit_signature_stroke_pixels / scale),
    );
    let markup = match settings.credit_link.is_empty() {
        true => format!(r#"<g class="genetic-credit">{body}</g>"#),
        false => format!(r#"<a href="{}" target="_blank" class="genetic-credit">{body}</a>"#, escape(&settings.credit_link)),
    };
    Some((markup, grown))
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
    let cast = shadow_layers(layers);
    format!(
        r#"<filter id="node-shadow" filterUnits="objectBoundingBox" x="-{}%" y="-{}%" width="{}%" height="{}%" color-interpolation-filters="sRGB">{cast}</filter>"#,
        share(left, width),
        share(top, height),
        100.0 + share(left, width) + share(right, width),
        100.0 + share(top, height) + share(bottom, height)
    )
}

/// The layers of a shadow, blurred and moved, each `[opacity, blur, right, down]`, and their merge.
pub(crate) fn shadow_layers(layers: &[[f64; 4]]) -> String {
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
    format!("{cast}<feMerge>{merge}</feMerge>")
}

/// The silhouette of a node: the boxes that together cover all it draws — the face with its tile, or the face and
/// the cards of its stack.
fn silhouette(node: &NodeGeometry, volume: Body) -> Vec<Area> {
    let face = node.area();
    let moved = |[left, top, right, bottom]: Area, [aside, down]: [f64; 2]| [left + aside, top + down, right + aside, bottom + down];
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
    let rect = |&[left, top, right, bottom]: &Area, class: &str| {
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

/// Where the engine that drew a picture lives: written into every picture, on its root and in a comment.
const GENERATOR_URL: &str = "https://github.com/shadrenkov/genetic";

/// Diagram SVG. The spec hash is in the data-spec-hash attribute: consumers use it to detect a stale picture.
/// `sequence` — the look of a sequence: the picture of another kind takes nothing from it.
/// Whether the picture shows a hint: on a relation, a node, a child, a tag plate, a frame, a title of a grid or a
/// group of a Gantt chart. Only such a picture carries the hint block, its script and its styles.
fn has_hints(geometry: &GeometryFile) -> bool {
    let in_nodes = geometry.nodes.iter().any(|node| {
        node.hint.is_some()
            || node.children.iter().flat_map(|children| &children.items).any(|child| child.hint.is_some())
            || node.tags.iter().flat_map(|tags| &tags.plates).any(|plate| plate.hint.is_some())
    });
    in_nodes
        || geometry.edges.iter().any(|edge| edge.hint.is_some())
        || geometry.frames.iter().any(|frame| frame.hint.is_some())
        || geometry.grid.iter().flat_map(|grid| &grid.titles).any(|title| title.hint.is_some())
        || geometry.gantt.iter().flat_map(|gantt| &gantt.bands).any(|band| band.hint.is_some())
}

pub fn render_svg(geometry: &GeometryFile, icons: &IconFolder, settings: &RenderSettings, sequence: &SequenceSettings) -> String {
    render_svg_with_block(geometry, icons, settings, sequence, None)
}

/// Diagram SVG, with a draw.io diagram when `block` is given: the root then ends with the attribute `content` that
/// holds it, and the spec and the layout are not written as metadata — the block carries them.
pub fn render_svg_with_block(
    geometry: &GeometryFile,
    icons: &IconFolder,
    settings: &RenderSettings,
    sequence: &SequenceSettings,
    block: Option<&str>,
) -> String {
    let look = (!geometry.trunks.is_empty()).then_some(sequence);
    let paints: Vec<Option<String>> = match look {
        Some(look) => geometry.edges.iter().map(|edge| step_paint(look, tone_of(geometry, &edge.from))).collect(),
        None => vec![None; geometry.edges.len()],
    };
    // The credit in the corner, after the layout: the canvas grows by the line it takes of its own.
    let credit = credit(geometry, settings);
    let [width, height] = geometry.view_box;
    let (width, height) = (number(width), number(height + credit.as_ref().map_or(0.0, |(_, grown)| *grown)));
    let shadow = geometry.style.shadow == Switch::On;
    let lit = geometry.style.face == Face::Lit;
    // A shaped node draws no tile: it follows no outline.
    let bodies: Vec<Body> = geometry
        .nodes
        .iter()
        .map(|node| match (node.outline_body(settings.outline_flatness_pixels).is_some(), Body::of(node.volume, settings)) {
            (true, Body::Tile(_)) => Body::Flat,
            (_, body) => body,
        })
        .collect();
    // The lines end on the volumes, and on the outlines of shaped nodes; their labels keep their places.
    let outlines: Vec<(Area, Vec<Vec<[f64; 2]>>)> =
        geometry.nodes.iter().filter_map(|node| Some((node.area(), node.outline_body(settings.outline_flatness_pixels)?))).collect();
    let volumes: Vec<(Area, [f64; 2])> = geometry
        .nodes
        .iter()
        .zip(&bodies)
        .filter(|(node, body)| **body != Body::Flat && node.shape.is_none())
        .map(|(node, body)| (node.area(), body.reach()))
        .collect();
    let edges: Vec<EdgeGeometry> =
        geometry.edges.iter().map(|edge| EdgeGeometry { points: drawn_on(&landed(&edge.points, &volumes), &outlines), ..edge.clone() }).collect();
    // The look of every relation of a type with a relation look; none — the line of every relation.
    // A step of a sequence whose type names no width is as wide as every step.
    let typed: Vec<Option<LineLook>> = edges
        .iter()
        .map(|edge| {
            let mut typed = line_look(edge, &geometry.node_types)?;
            let named = edge.kind.as_ref().and_then(|kind| geometry.node_types[kind].look.width).is_some();
            if let Some(look) = look.filter(|_| !named) {
                typed.width = look.step_width_pixels;
            }
            Some(typed)
        })
        .collect();
    // The band of every relation a diagram of nodes draws as a band; a sequence draws a band as a line.
    let bands: Vec<Option<&BandShape>> =
        typed.iter().map(|typed| typed.as_ref().and_then(|typed| typed.band.as_ref()).filter(|_| look.is_none())).collect();
    let banded = bands.iter().any(Option::is_some);
    // Every line keeps the curves of its corners clear of its crossings, over or under (`lines::crossed_points`): the
    // fade's reach on either side of a crossing, or the gap's where a crossing is cut.
    let room = if settings.crossing_fade > 0.0 { settings.crossing_fade } else { crate::drawing::lines::CROSSING_GAP };
    let edges: Vec<EdgeGeometry> = crate::drawing::lines::crossed_points(&edges, &bands)
        .into_iter()
        .zip(&edges)
        .map(|(points, edge)| EdgeGeometry { crossed: crate::picture::Crossed { points, room }, ..edge.clone() })
        .collect();
    let tiles =geometry.nodes.iter().zip(&bodies).filter(|(_, body)| matches!(body, Body::Tile(_)));
    let shadow_region = match &geometry.gantt {
        Some(_) => geometry.nodes.iter().fold([f64::MAX, f64::MAX], |[width, height], node| [width.min(node.width), height.min(node.height)]),
        None => SHADOW_REGION_NODE,
    };
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-label="{}" data-spec-hash="{}" data-generator="{GENERATOR_URL}">"#,
        escape(&geometry.title),
        escape(&geometry.spec_hash),
    );
    // The block goes to the end of the root once the rest is written: its characters take no glyphs.
    let root_end = svg.rfind('>').unwrap_or_default();
    let _ = writeln!(svg, "  <!-- Drawn by Genetic: {GENERATOR_URL} -->");
    // The styles go here once the rest is written: the font subsets are chosen by the characters of the picture.
    let styles_at = svg.len();
    let _ = writeln!(
        svg,
        "  <defs>\n    {}{}\n    {}\n    {}{}\n  </defs>",
        arrow_markers(),
        look.map(|look| {
            let untyped: Vec<Option<String>> = paints.iter().zip(&typed).filter(|(_, typed)| typed.is_none()).map(|(paint, _)| paint.clone()).collect();
            step_markers(&untyped, look)
        })
        .unwrap_or_default()
            + &typed_markers(typed.iter().zip(&bands).filter(|(_, band)| band.is_none()).filter_map(|(typed, _)| typed.as_ref())),
        glow_filters(),
        if shadow { shadow_filter(&settings.node_shadow_layers, shadow_region) } else { String::new() },
        match lit {
            true => format!("\n    {}", lit_gradients(geometry.nodes.iter().map(|node| node_tone(&node.node_type, &geometry.node_types)))),
            false => String::new(),
        } + &match tiles.clone().next() {
            Some(_) => format!("\n    {}", tile_gradients(tiles.map(|(node, _)| (node_tone(&node.node_type, &geometry.node_types), node.width)))),
            None => String::new(),
        }
    );
    // The masks of the lines that fade under their crossings go at the end of the definitions once the lines are laid.
    let defs_end = svg.rfind("\n  </defs>").unwrap_or(svg.len());
    let mut fades = String::new();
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
    // A sequence draws its frames by its model: their outline, and the fill of some types at a share of their own.
    let outline = FrameOutline::of(look);
    let fill_opacity = |frame: &FrameGeometry| {
        let own = look.zip(frame.frame_type.as_ref()).and_then(|(look, kind)| look.frame_fill_opacity.get(kind));
        own.copied().unwrap_or(settings.container_fill_opacity)
    };
    // The layers of the fills of `around` on a plate, each at the fill of its frame.
    let layers = |text_box: &TextBoxGeometry, around: Vec<&FrameGeometry>| -> String {
        around.into_iter().map(|frame| plate_layers(text_box, std::iter::once(frame), &geometry.node_types, fill_opacity(frame))).collect()
    };
    let _ = writeln!(
        svg,
        "{}",
        layer(
            "Frames",
            geometry
                .grid
                .iter()
                .flat_map(|grid| render_grid(grid, &geometry.node_types, icons, settings.container_fill_opacity))
                .chain(
                    geometry
                        .frames
                        .iter()
                        .map(|frame| {
                            let square = square_corners(frame, &geometry.frames);
                            let shared = shared_sides(frame, &geometry.frames).map(|side| side.is_some());
                            render_frame(frame, &geometry.node_types, fill_opacity(frame), square, shared, outline)
                        }),
                )
                .chain(band_dividers(&geometry.frames, &geometry.node_types))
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
                let trunk = trunk.zip(look).map(|(trunk, look)| render_trunk(trunk, tone_of(geometry, &node.id), look, plain));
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
            // Bands lie under the lines, a later band over an earlier one; a band crosses no gap and cuts none.
            // A gap never cuts a head off from its line: it goes into the other line of the crossing.
            let backs: Vec<[f64; 2]> = edges.iter().zip(&typed).map(|(edge, typed)| crate::drawing::lines::end_backs(edge, typed.as_ref())).collect();
            let stem = settings.crossing_stem;
            let gaps = match banded {
                false => crossing_gaps(&edges, &backs, stem),
                true => {
                    let lines: Vec<usize> = (0..edges.len()).filter(|&index| bands[index].is_none()).collect();
                    let line_backs: Vec<[f64; 2]> = lines.iter().map(|&index| backs[index]).collect();
                    let cut = crossing_gaps(&lines.iter().map(|&index| edges[index].clone()).collect::<Vec<_>>(), &line_backs, stem);
                    let mut gaps = vec![Vec::new(); edges.len()];
                    for (index, gap) in lines.into_iter().zip(cut) {
                        gaps[index] = gap;
                    }
                    gaps
                }
            };
            // A line that fades under its crossings is drawn whole, through its mask (`crossing_fades`).
            let fade = settings.crossing_fade;
            let masks: Vec<Option<String>> = match fade > 0.0 {
                true => gaps.iter().enumerate().map(|(index, gaps)| (!gaps.is_empty()).then(|| format!("gap-{index}"))).collect(),
                false => vec![None; edges.len()],
            };
            if fade > 0.0 {
                let profile = crate::drawing::lines::CrossingFade {
                    radius: fade,
                    least: settings.crossing_fade_least,
                    clear: settings.crossing_fade_clear,
                    fall: settings.crossing_fade_fall,
                    steps: settings.crossing_fade_steps,
                };
                fades = crossing_fades(&gaps, [&width, &height], profile);
            }
            let gaps: Vec<Vec<[f64; 2]>> = match fade > 0.0 {
                true => vec![Vec::new(); edges.len()],
                false => gaps,
            };
            let shared = shared_dashed_ends(&edges);
            // Lines that merge are drawn as one: a stretch a line of the same look drew before is not drawn again.
            // The colours each typed line is drawn with: lines of one drawn look merge, whatever their types' names.
            let colours: Vec<Option<[String; 2]>> = edges
                .iter()
                .map(|edge| {
                    let kind = edge.kind.as_ref()?;
                    Some(crate::looks::line_colours(kind, geometry.node_types.get(kind)?.relation()?))
                })
                .collect();
            let merged = match look {
                None => merged_stretches(&edges, &typed, &bands, &colours),
                Some(_) => vec![Merged::default(); edges.len()],
            };
            let band_shadow = shadow.then_some(settings.node_shadow_layers.as_slice());
            band_groups(&edges, &bands)
                .iter()
                .enumerate()
                .map(|(number, members)| render_band_group(members, &edges, &bands, typed.as_slice(), &merged, band_shadow.map(|layers| (layers, number))))
                .chain(
                    edges
                        .iter()
                        .zip(&gaps)
                        .zip(&paints)
                        .zip(shared)
                        .zip(&typed)
                        .zip(&bands)
                        .zip(&merged)
                        .zip(&masks)
                        .filter(|(((_, band), _), _)| band.is_none())
                        .map(|(((((((edge, gaps), paint), shared), typed), _), merged), mask)| {
                            let path = render_edge(edge, gaps, look.map(|look| (look, paint.as_deref())), shared, typed.as_ref(), merged);
                            match (mask, path.strip_prefix("<path ")) {
                                (Some(mask), Some(rest)) => format!(r#"<path mask="url(#{mask})" {rest}"#),
                                _ => path,
                            }
                        }),
                )
                .collect()
        })
    );
    svg.insert_str(defs_end, &fades);
    // The words of the signals wait for their layer above the relation labels.
    let mut signal_words = String::new();
    if geometry.style.animation == Switch::On {
        // A dot on a line of its own colour is lost: where the steps take the colour of their source, the dots
        // take the colour of the text.
        let inked = look.is_some_and(|look| look.step_color == StepColor::Source);
        let tone = |id: &str| if inked { INK_CLASS.to_string() } else { format!("s-{}", tone_of(geometry, id)) };
        let tones = |edge: &EdgeGeometry| [tone(&edge.from), tone(&edge.to)];
        // A sequence runs its signals one after another, as a round; other diagrams each by its own rhythm.
        let signals: Vec<[String; 2]> = match look {
            Some(look) => {
                let (turns, period) = signal_round(&edges, look);
                let waves = look.signal_interval_seconds > 0.0;
                edges.iter().zip(turns).map(|(edge, turn)| { let tones = tones(edge); render_round_signal(edge, [&tones[0], &tones[1]], turn, period, waves) }).collect()
            }
            None => {
                let rhythms = signal_rhythms(&edges, settings);
                edges
                    .iter()
                    .zip(rhythms)
                    .zip(&bands)
                    .map(|((edge, rhythm), band)| {
                        let tones = tones(edge);
                        render_signal(edge, [&tones[0], &tones[1]], rhythm, settings, *band)
                    })
                    .collect()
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
            .zip(&bands)
            .map(|(edge, band)| render_hover_rail(edge, *band))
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
                    // A plate only where the label lies over a line, a frame border, a node or another label.
                    let background = label_lies_over(geometry, index, settings.label_overlap_margin_pixels);
                    // A label inside its band reads on the band's fill.
                    let background = background && !bands[index].is_some_and(|band| label_inside_band(edge, band));
                    // The plate of a label inside blocks of steps takes their colour; on a diagram of nodes, the
                    // colour of the frames that hold it whole. Outside them it has the colour of the canvas.
                    let layers = edge.label.as_ref().and_then(|label| {
                        let around: Vec<&FrameGeometry> = match look {
                            Some(_) => geometry.frames.iter().filter(|frame| background && frame.steps.contains(&edge.id)).collect(),
                            None if background => plate_frames(&geometry.frames, &label.text_box),
                            None => return None,
                        };
                        Some(layers(&label.text_box, around))
                    });
                    render_edge_label(edge, background, layers)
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
                .filter(|frame| !frame.cell)
                .map(|frame| {
                    // The title of a block that lies over a trunk: its plate keeps it readable, in the colour
                    // of its block and of the blocks around it.
                    let block = !frame.steps.is_empty();
                    let background = block
                        && (geometry.trunks.iter().any(|trunk| overlaps(frame.title.area(), line_rect(trunk.from, trunk.to)))
                            || geometry.activations.iter().any(|bar| overlaps(frame.title.area(), bar.area())));
                    // On a diagram of nodes the plate of a title has the colour of the frames that hold it whole,
                    // its own among them, over the canvas.
                    let around: Vec<&FrameGeometry> = match look {
                        Some(_) => geometry.frames.iter().filter(|other| block && background && frame.steps.iter().all(|step| other.steps.contains(step))).collect(),
                        None if background => plate_frames(&geometry.frames, &frame.title),
                        None => Vec::new(),
                    };
                    let layers = layers(&frame.title, around);
                    render_frame_title(frame, &geometry.node_types, background, (look.is_some() || background).then_some(layers.as_str()))
                })
                .collect()
        )
    );
    if !signal_words.is_empty() {
        let _ = writeln!(svg, "  <g class=\"signal-layer\" aria-hidden=\"true\">\n  {signal_words}\n  </g>");
    }
    if let Some(legend) = &geometry.legend {
        let _ = writeln!(svg, "  {}", render_legend(legend, &geometry.node_types, icons, look, settings.swatch_reference_pixels));
    }
    // The credit goes here once the font is cut: the characters of its title take no glyph of it.
    let credit_at = svg.len();
    // The block of a hint, one for the picture, over all of it: the hint script fills it with the hint under the
    // pointer. The block is closed explicitly: inside a foreignObject of a picture written into a page, a closing
    // slash does not end an HTML element.
    let hinted = has_hints(geometry);
    if hinted {
        let _ = writeln!(
            svg,
            r#"  <foreignObject class="genetic-hint-holder" width="0" height="0"><div xmlns="http://www.w3.org/1999/xhtml" class="genetic-hint"></div></foreignObject>"#
        );
    }
    let _ = writeln!(
        svg,
        "  <script><![CDATA[\n{}\n  ]]></script>",
        compact_script(HOVER_JS)
    );
    if hinted {
        let hint = HINT_JS.replace("__HINT_DELAY__", &number(settings.hint_delay_seconds * MILLISECONDS));
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(&hint));
    }
    if geometry.gantt.is_some() {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(TODAY_JS));
    }
    if geometry.frames.iter().any(|frame| !frame.steps.is_empty()) {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(BLOCK_HOVER_JS));
    }
    if geometry.grid.is_some() {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(GRID_JS));
    }
    if typed.iter().any(Option::is_some) {
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(KIND_HOVER_JS));
    }
    if let Some(look) = look {
        let chain = STEP_CHAIN_JS.replace("__SLOT__", &number(look.hover_slot_seconds)).replace("__FASTEST__", &number(look.hover_fastest_pixels_per_second));
        let _ = writeln!(svg, "  <script><![CDATA[\n{}\n  ]]></script>", compact_script(&chain));
    }
    // A rule of the look of a sequence, of a lit face or of a volume goes only into a picture that uses it.
    let ink = if look.is_some_and(|look| look.step_color != StepColor::Neutral) { INK_CSS } else { "" };
    let (gantt_css, legend_css) = match geometry.gantt {
        Some(_) => (without_block_comments(GANTT_CSS), String::new()),
        None => (String::new(), focus_css(LEGEND_FOCUS_CSS, settings)),
    };
    let lit = if lit { lit_css(settings.node_lit_line[1]) } else { String::new() };
    let mut colors: BTreeMap<&str, ([bool; 2], [Tones; 2])> = BTreeMap::new();
    for (node, body) in geometry.nodes.iter().zip(&bodies).filter(|(_, body)| **body != Body::Flat) {
        let tone = node_tone(&node.node_type, &geometry.node_types);
        let entry = colors.entry(tone).or_insert_with(|| ([false; 2], side_tones(tone, &geometry.node_types, settings)));
        entry.0[usize::from(matches!(body, Body::Stack(_)))] = true;
    }
    let volume = if colors.is_empty() { String::new() } else { volume_css(&colors) };
    let children = children_css(geometry, settings);
    let tags = tags_css(geometry, settings);
    // What a pointer does not light fades as much as the model says for the kind of the picture.
    let dim = number(1.0 - geometry.gantt.as_ref().map_or(look.map_or(settings.hover_fade, |look| look.hover_fade), |gantt| gantt.hover_fade));
    let gridded = geometry.grid.is_some() || geometry.frames.iter().any(|frame| frame.band);
    let grid_css = match gridded {
        true => without_block_comments(GRID_CSS).replace("__HOVER_DIM__", &dim),
        false => String::new(),
    };
    // A grid takes the colours of the type grid, named by a band or not: the picture carries the type's colours.
    let mut css_types = std::borrow::Cow::Borrowed(&geometry.node_types);
    if let Some(style) = settings.node_types.get(GRID_TYPE).filter(|_| gridded && !geometry.node_types.contains_key(GRID_TYPE)) {
        css_types.to_mut().insert(GRID_TYPE.to_string(), style.clone());
    }
    let hint_css = if hinted { without_block_comments(HINT_CSS) } else { String::new() };
    // The lines and marks of outlines, only in a picture that draws one: a part's class follows the class of its type, so
    // the classes are sought anywhere in the attribute. Without the rule a line part — an open arc — takes the fill of
    // its type up to its chord: half a cylinder's cap painted.
    let shape_css = if SHAPE_PART_CLASSES.iter().any(|class| svg.contains(class)) { SHAPE_PARTS_CSS } else { "" };
    let styles = compact_styles(&with_light_fallbacks(&format!(
        "{}\n{}{ink}{lit}{volume}{children}{legend_css}{tags}{gantt_css}{grid_css}{hint_css}{shape_css}",
        without_block_comments(STYLE_CSS).replace("__HOVER_DIM__", &dim),
        node_type_css(
            &css_types,
            &typed.iter().flatten().map(|look| look.kind.as_str()).collect(),
            &typed.iter().zip(&bands).filter(|(_, band)| band.is_some()).filter_map(|(typed, _)| typed.as_ref().map(|look| look.kind.as_str())).collect()
        ) + if banded { BAND_CSS } else { "" }
    )));
    let fonts = font_styles(&svg, settings);
    if let Some((credit, _)) = &credit {
        svg.insert_str(credit_at, &format!("  {credit}\n"));
    }
    svg.insert_str(styles_at, &format!("  <style><![CDATA[\n{fonts}\n{styles}\n  ]]></style>\n"));
    // After the fonts: the characters of the spec are not drawn and take no glyphs.
    if let Some(text) = geometry.spec_text.as_ref().filter(|_| block.is_none()) {
        let _ = writeln!(svg, "  {SPEC_OPEN}{}{SPEC_CLOSE}", text.replace(CDATA_END, CDATA_SPLIT));
    }
    // The layout the picture was drawn from: a sequence and a Gantt chart have none.
    if let Some(text) = geometry.layout_text.as_ref().filter(|_| block.is_none()) {
        let _ = writeln!(svg, "  {LAYOUT_OPEN}{}{LAYOUT_CLOSE}", text.replace(CDATA_END, CDATA_SPLIT));
    }
    svg.push_str("</svg>\n");
    if let Some(block) = block {
        svg.insert_str(root_end, &format!(r#" {}="{}""#, crate::drawing::drawio::CONTENT_ATTRIBUTE, crate::drawing::drawio::xml_attr(block)));
    }
    svg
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

    /// A child with a link is a link of its own beside the body of its node, never inside the node's link; a node
    /// whose children have no link is wrapped whole, as before. A child carries no hover attribute.
    #[test]
    fn a_linked_child_is_a_sibling_of_its_node_link() {
        let settings = crate::settings::Settings::for_tests();
        let types = settings.render.node_types.clone();
        let draw = |children: serde_json::Value| {
            let spec: crate::spec::DiagramSpec = serde_json::from_value(serde_json::json!({
                "nodes": [{"id": "dock", "name": "Dock", "href": "dock.svg", "children": children}]
            }))
            .unwrap();
            let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
            let height = sizes.node_content[0].box_height as f64 * sizes.rail_pixels;
            let node = crate::drawing::geometry::node_geometry(&spec.nodes[0], &spec.tags, [0.0, 0.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, &sizes.node_content[0], &sizes.content);
            render_node(&node, &[], &IconFolder::new(None), &types, 12.0, None, false, None, Body::Flat)
        };
        let linked = draw(serde_json::json!([{"name": "Crane", "href": "crane.svg"}, {"name": "Tug"}]));
        assert!(linked.starts_with("<g id=\"node-dock\""), "{linked}");
        let node_link = linked.find("href=\"dock.svg\"").unwrap();
        let close = linked[node_link..].find("</a>").unwrap() + node_link;
        let child_link = linked.find("href=\"crane.svg\"").unwrap();
        assert!(child_link > close, "the link of a child lies after the node's link closes");
        assert!(linked[node_link..close].contains(">Tug<") && !linked[node_link..close].contains(">Crane<"));
        assert_eq!(linked.matches("data-node-id").count(), 1);
        let plain = draw(serde_json::json!([{"name": "Crane"}]));
        assert!(plain.starts_with("<a href=\"dock.svg\""), "{plain}");
        assert_eq!(plain.matches("<a ").count(), 1);
        // The types of the children, each once, for the hover of a type in the legend; none without typed children.
        assert!(!linked.contains("data-node-child-kinds") && !plain.contains("data-node-child-kinds"));
        let typed = draw(serde_json::json!([{"name": "Crane", "type": "security"}, {"name": "Tug", "type": "backend"}, {"name": "Lock", "type": "security"}]));
        assert!(typed.contains(r#" data-node-child-kinds="backend security" "#), "{typed}");
    }

    /// A node with a name and a description and no technology centres the two in its height; a node with a technology
    /// keeps the room of its line under them, so its block stands higher by half of it.
    #[test]
    fn a_node_without_a_technology_centres_its_texts() {
        let settings = crate::settings::Settings::for_tests();
        let types = settings.render.node_types.clone();
        let spec: crate::spec::DiagramSpec = serde_json::from_value(serde_json::json!({
            "nodes": [{"id": "dock", "name": "Dock", "description": "berths ships"}, {"id": "quay", "name": "Quay", "description": "berths ships", "technology": "Rust"}]
        }))
        .unwrap();
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let name_y = |index: usize| {
            let height = sizes.node_content[index].box_height as f64 * sizes.rail_pixels;
            let node = crate::drawing::geometry::node_geometry(&spec.nodes[index], &spec.tags, [0.0, 0.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, &sizes.node_content[index], &sizes.content);
            let svg = render_node(&node, &[], &IconFolder::new(None), &types, 12.0, None, false, None, Body::Flat);
            let name = svg.find(">Dock<").or(svg.find(">Quay<")).unwrap();
            let start = svg[..name].rfind("<text").unwrap();
            let y = svg[start..name].split(r#" y=""#).nth(1).unwrap().split('"').next().unwrap();
            y.parse::<f64>().unwrap()
        };
        let lift = (text::NODE_TECHNOLOGY_ROOM - text::NODE_TABLE_TOP_ROOM) / 2.0;
        assert!((name_y(0) - name_y(1) - lift).abs() < 1e-9, "{} {}", name_y(0), name_y(1));
    }

    /// A tagged node names its tags for the hover and draws a plate group per tag in the node's order, each with the
    /// classes of its colours; an untagged node has no tag attribute, and a picture without tags no tag style.
    #[test]
    fn plates_are_groups_of_their_tags() {
        let settings = crate::settings::Settings::for_tests();
        let types = settings.render.node_types.clone();
        let spec: crate::spec::DiagramSpec = serde_json::from_value(serde_json::json!({
            "tags": [{"id": "pub", "label": "public"}, {"id": "night", "label": "night & day", "color": "#123"}],
            "nodes": [{"id": "dock", "name": "Dock", "tags": ["night", "pub"]}, {"id": "tug", "name": "Tug"}]
        }))
        .unwrap();
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let draw = |index: usize| {
            let height = sizes.node_content[index].box_height as f64 * sizes.rail_pixels;
            let node = crate::drawing::geometry::node_geometry(&spec.nodes[index], &spec.tags, [0.0, 0.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, &sizes.node_content[index], &sizes.content);
            (render_node(&node, &[], &IconFolder::new(None), &types, 12.0, None, false, None, Body::Flat), node)
        };
        let (tagged, node) = draw(0);
        assert!(tagged.contains(r#"data-node-tags="night pub""#), "{tagged}");
        let night = tagged.find(r#"<g data-tag-id="night" class="tag-1-text"><rect "#).unwrap();
        let public = tagged.find(r#"<g data-tag-id="pub" class="tag-0-text"><rect "#).unwrap();
        assert!(night < public);
        assert!(tagged.contains(r#"class="tag-1"/>"#) && tagged.contains(">night &amp; day</text>"));
        let (plain, other) = draw(1);
        assert!(!plain.contains("data-node-tags") && !plain.contains("data-tag-id"));
        let geometry = |nodes: Vec<NodeGeometry>| GeometryFile {
            tags: crate::drawing::geometry::tag_styles(&spec, &nodes, &settings.tags),
            ..serde_json::from_value(serde_json::json!({"format_version": 1, "engine_version": "", "spec_hash": "", "title": "", "view_box": [1, 1], "nodes": [], "frames": [], "edges": [], "legend": null})).unwrap()
        };
        let css = tags_css(&geometry(vec![node, other.clone()]), &settings.render);
        assert!(css.contains("--tag-1-fill: #123;") && css.contains(".tag-0 { fill: var(--tag-0-fill); }"), "{css}");
        assert!(css.contains("--text: var(--tag-0-text);"));
        // The plates of the tag pointed at are ringed, the others fade, by the ring and the fade of the model.
        let opacity = number(1.0 - settings.render.focus_fade);
        assert!(css.contains(&format!("[data-tag-id]:not([data-tag-match]), svg[data-tag-focus] [data-legend] > [data-legend-semantic-kind]:not([data-kind-match]) {{ opacity: {opacity}; }}")), "{css}");
        assert!(css.contains(&format!("stroke-width: {}px; paint-order: stroke;", number(2.0 * settings.render.focus_ring_pixels))));
        assert_eq!(tags_css(&geometry(vec![other]), &settings.render), "");
    }

    /// The credit's signature ends on the right margin. It stands on the last row of the legend when the row leaves it
    /// room, and the canvas keeps its size; else on a line of its own under the legend, and the canvas grows by that
    /// line; an empty text draws none. The text is the title of the link.
    #[test]
    fn the_credit_stands_on_the_last_row_of_the_legend_or_on_a_line_under_it() {
        let settings = crate::settings::Settings::for_tests();
        let item = |baseline: f64| crate::picture::LegendItemGeometry {
            node_type: "backend".to_string(),
            label: "Service".to_string(),
            x: 24.0,
            baseline,
            line: None,
            swatch: true,
            kinds: Vec::new(),
        };
        let geometry = |end: f64| GeometryFile {
            legend: Some(LegendGeometry { title: "Legend".to_string(), x: 24.0, title_y: 120.0, items: vec![item(140.0), item(162.0)], tags: Vec::new(), end }),
            ..serde_json::from_value(serde_json::json!({"format_version": 1, "engine_version": "", "spec_hash": "", "title": "", "view_box": [600, 190], "nodes": [], "frames": [], "edges": [], "legend": null})).unwrap()
        };
        let render = &settings.render;
        // The transform of the signature: its scale, its origin and its baseline.
        let placed = |markup: &str| -> [f64; 3] {
            let matrix = markup.split(r#"transform="matrix("#).nth(1).and_then(|rest| rest.split(')').next()).unwrap();
            let values: Vec<f64> = matrix.split(' ').map(|value| value.parse().unwrap()).collect();
            [values[0], values[4], values[5]]
        };
        let ([ink_left, _, ink_width, _], _) = signature().unwrap();
        let (beside, grown) = credit(&geometry(200.0), render).unwrap();
        assert_eq!(grown, 0.0);
        let [scale, start, baseline] = placed(&beside);
        assert_eq!((baseline, number(start + (ink_left + ink_width) * scale)), (162.0, "576".to_string()), "{beside}");
        assert!(beside.contains(&format!("<title>{}</title>", render.credit_text)), "{beside}");
        assert!(beside.starts_with(&format!(r#"<a href="{}" target="_blank" class="genetic-credit">"#, render.credit_link)), "{beside}");
        let (under, grown) = credit(&geometry(560.0), render).unwrap();
        assert_eq!(grown, render.credit_line_pixels);
        assert_eq!(placed(&under)[2], 190.0 - render.canvas_margin_pixels + grown, "{under}");
        let svg = render_svg(&geometry(560.0), &IconFolder::new(None), render, &settings.sequence);
        assert!(svg.contains(&format!(r#"viewBox="0 0 600 {}""#, number(190.0 + grown))), "{svg}");
        assert!(svg.contains(r#"class="genetic-credit"><title>"#), "{svg}");
        let silent = crate::settings::RenderSettings { credit_text: String::new(), ..render.clone() };
        assert!(credit(&geometry(200.0), &silent).is_none());
    }

    /// A tag in the legend is one group the hover finds by the tag's id: its plate carries no id of its own.
    #[test]
    fn a_legend_tag_holds_one_tag_id() {
        let settings = crate::settings::Settings::for_tests();
        let spec: crate::spec::DiagramSpec =
            serde_json::from_value(serde_json::json!({"tags": [{"id": "pub", "label": "public", "description": "open"}], "nodes": []})).unwrap();
        let sizes = crate::content::TagSizes::of(&settings.tags);
        let plate = crate::drawing::geometry::plate_geometry(&spec.tags[0], 0, [10.0, 20.0], &sizes);
        let legend = LegendGeometry {
            title: "Legend".to_string(),
            x: 10.0,
            title_y: 10.0,
            items: Vec::new(),
            tags: vec![crate::picture::LegendTagGeometry { plate, description: "open".to_string(), x: 60.0, baseline: 29.0, kinds: Vec::new(), tags: Vec::new() }],
            end: 0.0,
        };
        let markup = render_legend(&legend, &settings.render.node_types, &IconFolder::new(None), None, settings.render.swatch_reference_pixels);
        assert_eq!(markup.matches("data-tag-id").count(), 1, "{markup}");
        assert!(markup.contains(r#"<g data-tag-id="pub"><g class="tag-0-text"><rect "#), "{markup}");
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

    /// A frame of nodes for the tests of plates: its box, its type, a cell of a table or not.
    fn frame_box(id: &str, [x, y, width, height]: [f64; 4], kind: Option<&str>, cell: bool) -> FrameGeometry {
        serde_json::from_value(serde_json::json!({
            "id": id, "label": id, "depth": 1, "x": x, "y": y, "width": width, "height": height,
            "title": {"x": x, "y": y, "width": 10, "height": 10, "size": 10}, "href": null, "type": kind, "cell": cell
        }))
        .unwrap()
    }

    /// The plate of a label takes the fill of the frames it lies in: every frame that holds the whole plate, outer
    /// first, each in the class its frame is drawn in, so in the colours of either theme. A plate across the border
    /// of a frame takes the colour of the area around that frame, the lowest it touches: across the border of the
    /// inner frame, the outer one; between two frames side by side, the frame around both; across the border of the
    /// outer frame, the canvas. A cell of a table stands for the table under it: first, in the fill of the grid;
    /// outside every frame there is nothing to lay over the plate.
    #[test]
    fn a_plate_takes_the_fill_of_the_frames_it_lies_in() {
        let settings = crate::settings::Settings::for_tests();
        let types = &settings.render.node_types;
        let frames = [
            frame_box("outer", [0.0, 0.0, 400.0, 300.0], Some("backend"), false),
            frame_box("inner", [20.0, 20.0, 200.0, 200.0], None, false),
            frame_box("beside", [240.0, 20.0, 140.0, 200.0], None, false),
            frame_box("cell", [30.0, 30.0, 100.0, 100.0], None, true),
        ];
        let plate = |x: f64, y: f64| TextBoxGeometry { x, y, width: 40.0, height: 14.0, size: 8.0 };
        let ids = |x: f64, y: f64| plate_frames(&frames, &plate(x, y)).iter().map(|frame| frame.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(50.0, 50.0), ["cell", "outer", "inner"]);
        // Across the border of the inner frame, mostly inside it: the outer frame alone, the lighter.
        assert_eq!(ids(185.0, 100.0), ["outer"]);
        // Between the inner frame and the one beside it: the frame around both.
        assert_eq!(ids(215.0, 100.0), ["outer"]);
        assert_eq!(ids(100.0, 260.0), ["outer"]);
        // Across the border of the outer frame: the canvas, as outside every frame.
        assert!(ids(370.0, 100.0).is_empty());
        assert!(ids(500.0, 500.0).is_empty());
        // A plate that ends on the inner frame's border covers half of its stroke, one that ends a little into the
        // stroke covers some: both cross the border. One clear of the stroke lies inside.
        assert_eq!(ids(50.0, 206.0), ["outer"]);
        assert_eq!(ids(50.0, 205.6), ["outer"]);
        assert_eq!(ids(50.0, 205.0), ["outer", "inner"]);
        let layers = plate_layers(&plate(50.0, 50.0), plate_frames(&frames, &plate(50.0, 50.0)).into_iter(), types, settings.render.container_fill_opacity);
        let drawn = render_frame(&frames[0], types, settings.render.container_fill_opacity, [false; 4], [false; 4], FrameOutline::PLAIN);
        let class = |text: &str, from: &str| text[text.find(from).unwrap()..].split(r#"class=""#).nth(1).unwrap().split(['"', ' ']).next().unwrap().to_string();
        assert_eq!(class(&layers, r#"data-frame-id="outer""#), "c-backend");
        assert_eq!(class(&drawn, r#"data-frame-id="outer""#), "c-backend");
        let opacity = format!(r#"fill-opacity="{}""#, number(settings.render.container_fill_opacity));
        assert!(layers.contains(&opacity) && drawn.contains(&opacity), "{layers}");
        assert!(layers.find(r#"data-frame-id="outer""#) < layers.find(r#"data-frame-id="inner""#));
        assert!(layers.contains(r#"data-frame-id="inner" x="50" y="50" width="40" height="14" rx="3" class="c-region""#), "{layers}");
        assert!(layers.starts_with(r#"<rect data-frame-id="cell" x="50" y="50" width="40" height="14" rx="3" class="grid-fill""#), "{layers}");
        // An untyped band of the grid gives the fill of the grid; a typed one keeps its type.
        let band = |kind: Option<&str>| FrameGeometry { band: true, ..frame_box("band", [0.0, 0.0, 400.0, 300.0], kind, false) };
        let lane = plate_layers(&plate(50.0, 50.0), [band(None)].iter(), types, settings.render.container_fill_opacity);
        assert_eq!(class(&lane, r#"data-frame-id="band""#), "grid-fill");
        let typed = plate_layers(&plate(50.0, 50.0), [band(Some("security"))].iter(), types, settings.render.container_fill_opacity);
        assert_eq!(class(&typed, r#"data-frame-id="band""#), "c-security");
        // The plate under the layers is the page; a plate with no frame under it keeps the mask.
        assert!(render_plate(&plate(50.0, 50.0), true, true).contains(r#"class="c-canvas""#));
        assert!(render_plate(&plate(500.0, 500.0), true, false).contains(r#"class="c-mask""#));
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
        let area = crate::pixels::grown(text_box.area(), 1.5);
        // A line through the text and a line just under the plate count; a line a clearance away does not.
        assert!(overlaps(area, line_rect([0.0, 27.0], [100.0, 27.0])));
        assert!(overlaps(area, line_rect([0.0, 35.0], [100.0, 35.0])));
        assert!(!overlaps(area, line_rect([0.0, 38.5], [100.0, 38.5])));
        assert!(!overlaps(area, line_rect([50.0, 0.0], [50.0, 100.0])));
    }

    fn frame(frame_type: Option<&str>) -> FrameGeometry {
        FrameGeometry {
            lineage: Vec::new(),
            id: "f".to_string(),
            label: "Frame".to_string(),
            depth: 1,
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 60.0,
            title: TextBoxGeometry { x: 4.0, y: 4.0, width: 40.0, height: 16.0, size: 9.0 },
            href: None,
            hint: None,
            frame_type: frame_type.map(str::to_string),
            line: crate::spec::LineStyle::Dashed,
            step_badge: false,
            cell: false,
            band: false,
            divider: None,
            steps: Vec::new(),
            shape: None,
        }
    }

    #[test]
    fn a_band_title_draws_its_step_number_on_a_plate() {
        let types = crate::project::tests::home().node_types(None).unwrap();
        let badged = FrameGeometry { label: "2. Decode".to_string(), step_badge: true, band: true, ..frame(None) };
        let title = render_frame_title(&badged, &types, false, None);
        assert!(title.contains(r#"rx="2.5" class="t-grid"/>"#) && title.contains(">2</text>"));
        assert!(title.contains(">Decode</text>") && !title.contains("2. Decode"));
        let plain = render_frame_title(&FrameGeometry { label: "2. Decode".to_string(), ..frame(None) }, &types, false, None);
        assert!(!plain.contains("step-plate") && plain.contains(">2. Decode</text>"));
    }

    /// A table: the outer border, one path of separators per line, the solid borders of the strips; a title
    /// cell names the frames of its cells and draws its number on a plate; the frame of a cell is not seen but keeps
    /// its id for the hover.
    #[test]
    fn a_table_draws_its_lines_and_title_cells() {
        let types = crate::project::tests::home().node_types(None).unwrap();
        let title = BandTitleGeometry {
            lineage: Vec::new(),
            id: "load".to_string(),
            row: false,
            x: 40.0,
            y: 0.0,
            width: 100.0,
            height: 28.0,
            text: TextBoxGeometry { x: 46.0, y: 6.0, width: 88.0, height: 12.0, size: 10.0 },
            step: Some("1".to_string()),
            lines: vec!["Load".to_string()],
            line_step: 13.0,
            description: None,
            description_lines: Vec::new(),
            description_step: 10.0,
            picture: None,
            band_type: None,
            href: None,
            hint: None,
            cells: vec![3, 4],
        };
        let grid = GridGeometry {
            x: 0.0,
            y: 0.0,
            width: 240.0,
            height: 200.0,
            cells: [40.0, 28.0],
            stroke: 1.0,
            separators: vec![
                GridLine { points: [[140.0, 0.0], [140.0, 200.0]], line: LineStyle::Dashed },
                GridLine { points: [[0.0, 100.0], [240.0, 100.0]], line: LineStyle::Dotted },
            ],
            rules: vec![
                GridLine { points: [[40.0, 0.0], [40.0, 200.0]], line: LineStyle::Solid },
                GridLine { points: [[0.0, 28.0], [240.0, 28.0]], line: LineStyle::Solid },
            ],
            titles: vec![title],
            tints: Vec::new(),
            areas: Vec::new(),
        };
        let parts = render_grid(&grid, &types, &IconFolder::new(None), 0.3).join("");
        assert!(parts.contains(r#"<path d="M 140 0 V 200" class="grid-separator line-dashed" stroke-width="1"/>"#), "{parts}");
        assert!(parts.contains(r#"<path d="M 0 100 H 240" class="grid-separator line-dotted" stroke-width="1"/>"#));
        assert!(parts.contains(r#"<path d="M 40 0 V 200 M 0 28 H 240" class="grid-rule" stroke-width="1"/>"#));
        assert!(parts.contains(r#"<g data-grid-cells="3 4" data-grid-title="load">"#));
        assert!(parts.contains(r#"rx="2.5" class="t-grid"/>"#) && parts.contains(">1</text>") && parts.contains(">Load</text>"));
        // An untyped title cell carries no type mark.
        assert!(parts.contains(r#"class="t-grid" font-size="#) && !parts.contains("semantic-sigil"), "{parts}");
        let cell = render_frame(&FrameGeometry { id: "crew/load".to_string(), cell: true, ..frame(None) }, &types, 0.3, [false; 4], [false; 4], FrameOutline::PLAIN);
        assert_eq!(cell, r#"<path data-frame-id="crew/load" d="M0 0h100v60h-100z" class="grid-cell"/>"#);
    }

    /// A rich title cell: the description under the title, muted, and no border of its own; the tint of a typed band
    /// in the fill of its type at the opacity of a typed frame, with no stroke, naming the frames of its cells. A table
    /// without them writes no such element.
    #[test]
    fn a_rich_title_cell_draws_its_description_and_tint() {
        let types = crate::project::tests::home().node_types(None).unwrap();
        let title = BandTitleGeometry {
            lineage: Vec::new(),
            id: "crew".to_string(),
            row: true,
            x: 0.0,
            y: 28.0,
            width: 120.0,
            height: 80.0,
            text: TextBoxGeometry { x: 9.0, y: 37.0, width: 102.0, height: 12.0, size: 10.0 },
            step: None,
            lines: vec!["Crew".to_string()],
            line_step: 13.0,
            description: Some(TextBoxGeometry { x: 9.0, y: 52.0, width: 102.0, height: 20.8, size: 9.0 }),
            description_lines: vec!["flies the cargo".to_string(), "from the pier".to_string()],
            description_step: 10.0,
            picture: None,
            band_type: Some("external".to_string()),
            href: None,
            hint: None,
            cells: vec![2],
        };
        let tint = crate::picture::GridTint { x: 0.0, y: 28.0, width: 240.0, height: 80.0, band_type: "external".to_string(), rounded: [false; 4], cells: vec![2], area: false };
        let grid = GridGeometry {
            x: 0.0,
            y: 0.0,
            width: 240.0,
            height: 108.0,
            cells: [120.0, 28.0],
            stroke: 1.0,
            separators: Vec::new(),
            rules: Vec::new(),
            titles: vec![title],
            tints: vec![tint],
            areas: Vec::new(),
        };
        let parts = render_grid(&grid, &types, &IconFolder::new(None), 0.3).join("");
        assert!(parts.contains(r#"<path data-grid-cells="2" d="M 0 28 L 240 28"#), "{parts}");
        assert!(parts.contains(r#"class="c-external" fill-opacity="0.3" stroke-width="0"/>"#));
        assert!(!parts.contains("line-dashed"));
        // A title over its description: its lines centred on the middle of the text.
        assert!(parts.contains(r#"class="t-muted" font-size="9" text-anchor="middle">flies the cargo</text>"#) && parts.contains(">from the pier</text>"), "{parts}");
        assert!(parts.contains(r#"class="t-external" font-size="10" font-weight="600">Crew</text>"#));
        assert!(parts.contains("semantic-sigil s-external"));
        // A picture stands for the icon of the type: the title keeps the type's colour and has no icon.
        let pictured = BandTitleGeometry { picture: Some(PictureGeometry { name: "wing".into(), x: 0.0, y: 28.0, size: 20.0 }), ..grid.titles[0].clone() };
        let drawn = render_band_title(&pictured, &types, &IconFolder::new(None));
        assert!(!drawn.contains("semantic-sigil") && drawn.contains(r#"class="t-external""#), "{drawn}");
        let plain = render_grid(&GridGeometry { tints: Vec::new(), titles: Vec::new(), ..grid }, &types, &IconFolder::new(None), 0.3).join("");
        assert!(!plain.contains("fill-opacity") && !plain.contains("t-muted"));
    }

    #[test]
    fn typed_frame_takes_type_colours_and_pale_fill() {
        let types = crate::project::tests::home().node_types(None).unwrap();
        let plain = render_frame(&frame(None), &types, 0.3, [false; 4], [false; 4], FrameOutline::PLAIN);
        assert!(plain.contains(r#"class="c-region line-dashed" stroke-width="1""#));
        assert!(!plain.contains("fill-opacity"));
        let typed = render_frame(&frame(Some("backend")), &types, 0.3, [false; 4], [false; 4], FrameOutline::PLAIN);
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
        let types = crate::project::tests::home().node_types(None).unwrap();
        let mut linked = frame(Some("backend"));
        linked.href = Some("docs/dock.html".to_string());
        // The frame line and its fill are not a link.
        assert!(!render_frame(&linked, &types, 0.3, [false; 4], [false; 4], FrameOutline::PLAIN).contains("<a "));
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

    /// A sequence draws a band as a line: the legend sample of a band type is the line of its outline colour with its
    /// head, not a band.
    #[test]
    fn a_band_type_in_a_sequence_has_a_line_in_the_legend() {
        let spec = crate::spec::tests::spec_from_json(
            r##"{"types":{"flow":{"legend":"Flow","band":14}},"nodes":[{"id":"a","name":"A"}]}"##,
        );
        let settings = crate::settings::Settings::for_tests();
        let types = crate::looks::merged_types(&settings.render.node_types, &spec, std::path::Path::new(".")).unwrap();
        let item = crate::picture::LegendItemGeometry { node_type: "flow".into(), label: "Flow".into(), x: 0.0, baseline: 20.0, line: Some(40.0), swatch: false, kinds: Vec::new() };
        let legend = LegendGeometry { title: "Legend".into(), x: 0.0, title_y: 0.0, items: vec![item], tags: Vec::new(), end: 0.0 };
        let banded = render_legend(&legend, &types, &IconFolder::new(None), None, settings.render.swatch_reference_pixels);
        assert!(banded.contains(r#"<g class="band">"#), "{banded}");
        let lined = render_legend(&legend, &types, &IconFolder::new(None), Some(&settings.sequence), settings.render.swatch_reference_pixels);
        assert!(!lined.contains(r#"class="band""#) && lined.contains(r#"class="l-flow""#) && lined.contains("marker-end"), "{lined}");
    }

    /// Lanes share their borders: each border is drawn once, apart from the outlines of the lanes, in the line of the
    /// lane that sets one — of two the upper —, else the dashed border of the grid; in the colour of the typed lane.
    /// A lane draws its fill whole and its outline without the shared sides. A shared border names both lanes.
    #[test]
    fn lanes_draw_a_shared_border_once_in_the_look_of_its_lane() {
        let settings = crate::settings::Settings::for_tests();
        let types = &settings.render.node_types;
        let lane = |id: &str, y: f64, kind: Option<&str>, line: &str, divider: Option<&str>| -> FrameGeometry {
            serde_json::from_value(serde_json::json!({
                "id": id, "label": id, "depth": 1, "x": 0, "y": y, "width": 200, "height": 100,
                "title": {"x": 0, "y": y, "width": 10, "height": 10, "size": 10}, "href": null, "type": kind,
                "line": line, "band": true, "divider": divider
            }))
            .unwrap()
        };
        let lanes = [
            lane("top", 0.0, None, "solid", Some("dashed")),
            lane("guard", 100.0, Some("backend"), "dotted", None),
            lane("low", 200.0, None, "solid", Some("dashed")),
            lane("floor", 300.0, None, "solid", Some("dashed")),
        ];
        assert_eq!(shared_sides(&lanes[1], &lanes), [Some(0), None, Some(2), None]);
        let middle = render_frame(&lanes[1], types, 0.3, square_corners(&lanes[1], &lanes), shared_sides(&lanes[1], &lanes).map(|side| side.is_some()), FrameOutline::PLAIN);
        assert!(middle.contains(r#"class="c-backend line-dotted" fill-opacity="0.3" stroke-width="0"/>"#), "{middle}");
        assert!(middle.contains(r#"<path data-frame-outline="guard" d="M 200 100 L 200 200 M 0 200 L 0 100" class="s-backend line-dotted" stroke="currentColor" fill="none" stroke-width="1"/>"#), "{middle}");
        let dividers = band_dividers(&lanes, types);
        assert_eq!(dividers, [
            r#"<path data-frame-outline="guard top" d="M 0 100 H 200" class="s-backend line-dotted" stroke="currentColor" fill="none" stroke-width="1"/>"#,
            r#"<path data-frame-outline="guard low" d="M 0 200 H 200" class="s-backend line-dotted" stroke="currentColor" fill="none" stroke-width="1"/>"#,
            r#"<path data-frame-outline="low floor" d="M 0 300 H 200" class="grid-line line-dashed" stroke-width="1"/>"#,
        ]);
        // An untyped lane: its fill in the colours of the grid, its open outline a line with no fill.
        let low = render_frame(&lanes[2], types, 0.3, square_corners(&lanes[2], &lanes), shared_sides(&lanes[2], &lanes).map(|side| side.is_some()), FrameOutline::PLAIN);
        assert!(low.contains(r#"class="grid-band" stroke-width="0"/>"#) && low.contains(r#"class="grid-line" stroke-width="1"/>"#), "{low}");
    }


    /// The straight pieces and the curves of a drawn path.
    fn path_pieces(d: &str) -> (Vec<[[f64; 2]; 2]>, Vec<Vec<f64>>) {
        let words: Vec<&str> = d.split_whitespace().collect();
        let (mut straight, mut curves, mut at, mut index) = (Vec::new(), Vec::new(), [0.0, 0.0], 0);
        let number = |index: usize| words[index].parse::<f64>().unwrap();
        while index < words.len() {
            match words[index] {
                "M" => at = [number(index + 1), number(index + 2)],
                "L" => {
                    let to = [number(index + 1), number(index + 2)];
                    straight.push([at, to]);
                    at = to;
                }
                "C" => {
                    let mut curve = vec![at[0], at[1]];
                    curve.extend((1..=6).map(|step| number(index + step)));
                    at = [number(index + 5), number(index + 6)];
                    curves.push(curve);
                    index += 4;
                }
                word => panic!("a path word {word}"),
            }
            index += 3;
        }
        (straight, curves)
    }

    /// The length two straight pieces run along each other.
    fn run_together(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> f64 {
        let along_x = a[0][1] == a[1][1] && b[0][1] == b[1][1] && a[0][1] == b[0][1];
        let along_y = a[0][0] == a[1][0] && b[0][0] == b[1][0] && a[0][0] == b[0][0];
        let axis = if along_x { 0 } else if along_y { 1 } else { return 0.0 };
        let span = |piece: [[f64; 2]; 2]| (piece[0][axis].min(piece[1][axis]), piece[0][axis].max(piece[1][axis]));
        let ((a_low, a_high), (b_low, b_high)) = (span(a), span(b));
        (a_high.min(b_high) - a_low.max(b_low)).max(0.0)
    }

    /// A line part of an outline is stroked only: a picture with a cylinder and a tube and no mark writes the rule that
    /// takes the fill off it, so the open arc of a cap is not filled to its chord.
    #[test]
    fn a_line_part_is_never_filled() {
        let mut settings = crate::settings::Settings::for_tests();
        let spec = r#"{"types":{"ledger":{"type":"database","shape":"cylinder"},"line":{"type":"messagebus","shape":"tube"}},
            "nodes":[{"id":"ledger","name":"Freight ledger","type":"ledger"},{"id":"queue","name":"Berth queue","type":"line"}],
            "relations":[{"from":"queue","to":"ledger"}]}"#;
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        settings.render.node_types = crate::looks::merged_types(&settings.render.node_types, &loaded.spec, std::path::Path::new(".")).unwrap();
        let graph = crate::graph::DiagramGraph::from_spec(&loaded.spec).unwrap();
        let sizes = crate::sizes::RailSizes::new(&loaded.spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let (geometry, _) = crate::commands::pipeline::geometry_of(&loaded, &graph, &sizes, &settings, &genes, None).unwrap();
        let svg = render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        assert!(svg.contains(r#"class="c-ledger shape-line""#) && svg.contains(r#"class="c-line shape-line""#), "the caps of the cylinder and the tube");
        assert!(!svg.contains("class=\"shape-") && svg.contains(".shape-line{fill:none"), "{svg}");
    }

    /// Bands of one look that run together into one node: their outlines along the shared stretch are drawn once — a
    /// later band's outline cut there, its whole line kept in `data-flow-d` for the hover —, their fills whole.
    #[test]
    fn bands_that_merge_draw_their_outline_once() {
        let mut settings = crate::settings::Settings::for_tests();
        let spec = r#"{"types":{"tally":{"legend":"Tally flow","band":8}},
            "nodes":[{"id":"office","name":"Harbour office"},{"id":"north","name":"North pier"},
            {"id":"south","name":"South pier"},{"id":"east","name":"East pier"}],
            "relations":[{"from":"north","to":"office","fan":"tallies","type":"tally"},{"from":"south","to":"office","fan":"tallies","type":"tally"},
                {"from":"east","to":"office","fan":"tallies","type":"tally"}],
            "fans":[{"id":"tallies"}],
            "flows":[{"id":"piers","kind":"column","items":["north","south","east"]}]}"#;
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        settings.render.node_types = crate::looks::merged_types(&settings.render.node_types, &loaded.spec, std::path::Path::new(".")).unwrap();
        let graph = crate::graph::DiagramGraph::from_spec(&loaded.spec).unwrap();
        let sizes = crate::sizes::RailSizes::new(&loaded.spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let (geometry, _) = crate::commands::pipeline::geometry_of(&loaded, &graph, &sizes, &settings, &genes, None).unwrap();
        let svg = render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let attribute = |element: &str, name: &str| element.split(&format!(" {name}=\"")).nth(1).map(|rest| rest.split('"').next().unwrap().to_string());
        let parts: Vec<(String, String, Option<String>)> = svg
            .split("<path data-edge-from=")
            .skip(1)
            .map(|element| element.split("/>").next().unwrap())
            .map(|element| (attribute(element, "class").unwrap(), attribute(element, "d").unwrap(), attribute(element, "data-flow-d")))
            .collect();
        let outlines: Vec<&(String, String, Option<String>)> = parts.iter().filter(|(class, ..)| class.starts_with("l-tally")).collect();
        let fills: Vec<&(String, String, Option<String>)> = parts.iter().filter(|(class, ..)| class.starts_with("bf-tally")).collect();
        assert_eq!((outlines.len(), fills.len()), (3, 3), "{svg}");
        // The fills keep the whole lines; an outline cut keeps its whole line for the hover.
        assert!(outlines.iter().any(|(_, _, flow)| flow.is_some()), "no outline cut: {svg}");
        for ((_, d, flow), (_, fill, _)) in outlines.iter().zip(&fills) {
            assert_eq!(flow.as_ref().unwrap_or(d), fill);
        }
        let pieces: Vec<Vec<[[f64; 2]; 2]>> = outlines.iter().map(|(_, d, _)| path_pieces(d).0).collect();
        for (a, straight) in pieces.iter().enumerate() {
            for other in pieces.iter().skip(a + 1) {
                let together: f64 = straight.iter().map(|&one| other.iter().map(|&piece| run_together(one, piece)).sum::<f64>()).sum();
                assert!(together < 1e-6, "two outlines drawn along one stretch, {together} px: {svg}");
            }
        }
    }

    #[test]
    fn lines_that_merge_are_drawn_once_as_one_line() {
        let settings = crate::settings::Settings::for_tests();
        let spec = r#"{"nodes":[{"id":"office","name":"Harbour office"},{"id":"north","name":"North pier"},
            {"id":"south","name":"South pier"},{"id":"east","name":"East pier"}],
            "relations":[{"from":"north","to":"office","fan":"tallies"},{"from":"south","to":"office","fan":"tallies"},
                {"from":"east","to":"office","fan":"tallies"}],
            "fans":[{"id":"tallies","label":"sends the tallies"}],
            "flows":[{"id":"piers","kind":"column","items":["north","south","east"]}]}"#;
        let loaded = crate::spec::spec_of_bytes(spec.as_bytes().to_vec(), &[]).unwrap();
        let graph = crate::graph::DiagramGraph::from_spec(&loaded.spec).unwrap();
        let sizes = crate::sizes::RailSizes::new(&loaded.spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let (geometry, _) = crate::commands::pipeline::geometry_of(&loaded, &graph, &sizes, &settings, &genes, None).unwrap();
        // The routes share a trunk: two relations run together along a stretch.
        let routes: Vec<Vec<[[f64; 2]; 2]>> = geometry.edges.iter().map(|edge| edge.points.windows(2).map(|pair| [pair[0], pair[1]]).collect()).collect();
        let shared = (0..routes.len()).any(|a| {
            (a + 1..routes.len()).any(|b| routes[a].iter().any(|&one| routes[b].iter().any(|&other| run_together(one, other) > 1.0)))
        });
        assert!(shared, "the fan shares no trunk: {:?}", geometry.edges.iter().map(|edge| &edge.points).collect::<Vec<_>>());
        // In the picture no two lines of one look are drawn along the same stretch or the same curve.
        let svg = render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let lines: Vec<(String, (Vec<[[f64; 2]; 2]>, Vec<Vec<f64>>))> = svg
            .split("<path data-edge-from=")
            .skip(1)
            .map(|element| {
                let element = element.split("/>").next().unwrap();
                let attribute = |name: &str| element.split(&format!(" {name}=\"")).nth(1).unwrap().split('"').next().unwrap().to_string();
                (attribute("class"), path_pieces(&attribute("d")))
            })
            .collect();
        assert_eq!(lines.len(), 3, "{svg}");
        assert_eq!(svg.matches("marker-end=").count(), 1, "one head where the three meet");
        for (a, (class, (straight, curves))) in lines.iter().enumerate() {
            for (other_class, (other_straight, other_curves)) in lines.iter().skip(a + 1) {
                if class != other_class {
                    continue;
                }
                let together: f64 = straight.iter().map(|&one| other_straight.iter().map(|&other| run_together(one, other)).sum::<f64>()).sum();
                assert!(together < 1e-6, "two lines of {class} drawn along one stretch, {together} px");
                assert!(curves.iter().all(|curve| !other_curves.contains(curve)), "two lines of {class} drawn on one curve");
            }
        }
    }
}
