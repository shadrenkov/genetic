//! Types shared by nodes and relations, and how a relation is drawn. The types of the engine serve both; a spec adds
//! types and overrides fields of known ones in its section `types`. A relation takes its own `type`, else the type of
//! its source node; the relation look of that type — its colour, width, line and heads — is how its line is drawn. A
//! type without a relation look draws the neutral line of every relation. The heads are those of the catalogue
//! `assets/heads.toml`, embedded in the binary: a type names the head at the start and at the end of its lines by name,
//! and the picture draws each head a type uses as a `<marker>` of its own, in the colour of the type's lines, sized by
//! the width of the line. The measures of a drawn relation the geometry needs before the picture are here too: where
//! the point of a head stands, how far back the head of a band reaches, the dash patterns of the lines.

use crate::settings::{NodeTypeStyle, RelationLook};
use crate::spec::{DiagramSpec, LineStyle};
use serde::Deserialize;
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;
use std::sync::OnceLock;
use crate::pixels::{Area, piece_area};

pub type NodeTypes = BTreeMap<String, NodeTypeStyle>;

/// Half the width of a head across the line it ends, pixels: the head is drawn in units of the line width, and a
/// head drawn in strokes reaches half a stroke past its outline.
fn head_half_width(head: &Head, width: f64) -> f64 {
    let stroke = if head.filled { 0.0 } else { width };
    (head.width * width + stroke) / 2.0
}

/// How far a relation drawn without a type reaches across itself from its middle at its start and at its end,
/// pixels: half its line, and half its arrowhead at the end.
pub fn plain_half_reach() -> [f64; 2] {
    let arrow = head(DEFAULT_END).map_or(RELATION_WIDTH / 2.0, |head| head_half_width(&head, RELATION_WIDTH));
    [RELATION_WIDTH / 2.0, arrow]
}

/// The width of the line of every relation, pixels: a type that names no width keeps it.
pub const RELATION_WIDTH: f64 = 1.5;
/// The colour of the line of every relation: a type that names no colour keeps it.
const RELATION_COLOUR: &str = "var(--arrow)";
/// The head at the end of a band that names none.
const BAND_HEAD: &str = "block";
/// The outline of a band, pixels: as wide as the border of a node.
pub const BAND_OUTLINE: f64 = 1.5;
/// The length of the head of a band keeps the proportions of the head of the catalogue in a box this many band widths
/// across, so the block head is as long as the band is wide.
pub const BAND_HEAD_SPREAD: f64 = 2.0;
/// The head of a band is this many band widths across, wider than its box along: its barbs stand well out of the band
/// on both sides, and never run into the body of a band that turns just before its head.
pub const BAND_HEAD_ACROSS: f64 = 2.6;
/// The inner side of a turn of a band is rounded with this radius, pixels: the line of the band turns on a radius of
/// half the band, its outline and this.
pub const BAND_INNER_RADIUS: f64 = 6.0;

/// The point of the head of a relation stands this far from the edge of its target: on the outer side of a border
/// of 1.5, touching it. The line runs under the head as far as `ARROW_HEAD_UNDER` from its point: the head is 5
/// units of the marker long at a line of 1.5, and the line keeps one unit under its base, so no seam shows.
pub(crate) const ARROW_TIP_GAP: f64 = 0.75;
pub(crate) const ARROW_HEAD_UNDER: f64 = 6.0;

/// The dash patterns of relation lines, dash and gap in pixels, as the style sheet draws them: `svg path.line-dashed`,
/// `svg .line-dotted` and `.a-security` of `assets/style.css`. A change of one is a change of the other.
pub(crate) const DASHED_RELATION: [f64; 2] = [5.0, 4.0];
pub(crate) const DOTTED_RELATION: [f64; 2] = [0.1, 4.0];
pub(crate) const SECURITY_RELATION: [f64; 2] = [5.0, 5.0];

/// The length after which the dashes of a relation line in this line style repeat; none for a solid line.
pub(crate) fn line_dash_period(line: LineStyle) -> Option<f64> {
    let [dash, gap] = match line {
        LineStyle::Dashed => DASHED_RELATION,
        LineStyle::Dotted => DOTTED_RELATION,
        LineStyle::Solid => return None,
    };
    Some(dash + gap)
}

/// The spec's types over the engine's, as a drawing resolves them: for tests.
#[cfg(test)]
pub(crate) fn merged_types(_types: &NodeTypes, spec: &DiagramSpec, folder: &Path) -> Result<NodeTypes, String> {
    let value = serde_json::json!({"types": spec.types});
    crate::cascade::engine_book().with_spec(&value, Some(folder))?.node_types(&[])
}

/// A colour a style sheet takes as it is: a name, `#hex`, or a function of numbers.
fn plain_colour(colour: &str) -> bool {
    !colour.trim().is_empty() && colour.chars().all(|character| character.is_ascii_alphanumeric() || "#(),.% -".contains(character))
}

/// The relation look of a type: heads of the catalogue, colours, a width, and a band without a head at its start.
pub(crate) fn check_look(id: &str, look: &RelationLook) -> Result<(), String> {
    for name in [&look.start, &look.end].into_iter().flatten() {
        if head(name).is_none() {
            return Err(format!("type \"{id}\": unknown head \"{name}\"; heads: {}", head_names().join(", ")));
        }
    }
    if look.band.is_some() && look.start.is_some() {
        return Err(format!("type \"{id}\": a band has no head at its start"));
    }
    if let Some(colour) = [&look.color, &look.color_dark].into_iter().flatten().find(|colour| !plain_colour(colour)) {
        return Err(format!("type \"{id}\": colour \"{colour}\" is not a colour"));
    }
    let widths = look.width.into_iter().chain(look.band);
    if let Some(width) = widths.into_iter().find(|width| !(width.is_finite() && *width > 0.0)) {
        return Err(format!("type \"{id}\": width {width} is not a positive number of pixels"));
    }
    Ok(())
}

/// Every type a relation names is a type.
pub(crate) fn check_relations(spec: &DiagramSpec, types: &NodeTypes) -> Result<(), String> {
    for relation in &spec.relations {
        if let Some(kind) = relation.relation_type.as_ref().filter(|kind| !types.contains_key(*kind)) {
            return Err(format!("relation {} → {}: unknown type \"{kind}\"", relation.from, relation.to));
        }
    }
    Ok(())
}

/// The type of a relation: its own, else the type of its source node.
fn relation_type(spec: &DiagramSpec, index: usize) -> Option<&str> {
    let relation = &spec.relations[index];
    relation
        .relation_type
        .as_deref()
        .or_else(|| spec.nodes.iter().find(|node| node.id == relation.from).map(|node| node.node_type.as_str()))
}

/// The type whose relation look — or the author's CSS — the relation takes; none — it is drawn as every relation is.
pub fn relation_kind(spec: &DiagramSpec, index: usize, types: &NodeTypes) -> Option<String> {
    relation_type(spec, index).filter(|kind| types.get(*kind).is_some_and(|style| style.relation().is_some() || !style.css.is_empty())).map(str::to_string)
}

/// The look of a relation's line: that of its type; none for a relation of no type with a relation look.
pub fn relation_look(spec: &DiagramSpec, index: usize, types: &NodeTypes) -> Option<LineLook> {
    relation_kind(spec, index, types).and_then(|kind| LineLook::of(&kind, &types[&kind]))
}

/// The line of a relation: its own, else the line of its type's relation look, else solid.
pub fn relation_line(spec: &DiagramSpec, index: usize, types: &NodeTypes) -> LineStyle {
    let look = relation_kind(spec, index, types).and_then(|kind| types[&kind].relation().and_then(|look| look.line));
    spec.relations[index].line.or(look).unwrap_or_default()
}

/// How a line of a type is drawn: its width and its heads; its colours come from the style sheet by the type.
#[derive(Debug, Clone, PartialEq)]
pub struct LineLook {
    pub kind: String,
    pub width: f64,
    pub start: Option<Head>,
    pub end: Option<Head>,
    /// The band a diagram of nodes draws; none — a line. A sequence draws a band as the line of the other fields.
    pub band: Option<BandShape>,
}

impl LineLook {
    /// The look of the lines of `kind`, a type with a relation look. A band is a line of its outline colour too —
    /// no head at its start, its own head at the end —, as a sequence draws it.
    pub fn of(kind: &str, style: &NodeTypeStyle) -> Option<LineLook> {
        let look = style.relation()?;
        let drawn = |name: &str| head(name).filter(Head::drawn);
        let end = look.end.as_deref().unwrap_or(match look.band {
            Some(_) => BAND_HEAD,
            None => DEFAULT_END,
        });
        let end = drawn(end);
        Some(LineLook {
            kind: kind.to_string(),
            width: look.width.unwrap_or(RELATION_WIDTH),
            start: look.start.as_deref().and_then(drawn),
            band: look.band.map(|width| BandShape { width, head: end.clone() }),
            end,
        })
    }

    /// How far the line reaches across itself from its middle at its start and at its end, pixels: half its width,
    /// or half its head where a head stands there — a head drawn in strokes reaches half a stroke further.
    pub fn half_reach(&self) -> [f64; 2] {
        [&self.start, &self.end].map(|head| match head {
            Some(head) => head_half_width(head, self.width).max(self.width / 2.0),
            None => self.width / 2.0,
        })
    }

    /// The room the heads take along the line at its start and at its end, pixels: from the border to the back of
    /// the head. A band has its head at the end alone.
    pub fn head_reach(&self) -> [f64; 2] {
        if let Some(band) = &self.band {
            return [0.0, band.head_length()];
        }
        [&self.start, &self.end].map(|head| head.as_ref().map_or(0.0, |head| head.length * self.width))
    }
}

/// A band as it is drawn: its width and the head at its end, none for a band that ends flush at its target. The
/// head stands in a box `BAND_HEAD_ACROSS` band widths across, the catalogue's shape scaled into it, as long as in a
/// box `BAND_HEAD_SPREAD` band widths across.
#[derive(Debug, Clone, PartialEq)]
pub struct BandShape {
    pub width: f64,
    pub head: Option<Head>,
}

impl BandShape {
    /// Pixels per unit of the box of the head, along the band.
    pub fn head_unit(&self) -> f64 {
        self.head.as_ref().map_or(0.0, |head| self.width * BAND_HEAD_SPREAD / head.width)
    }

    /// Pixels per unit of the box of the head, across the band.
    pub fn head_unit_across(&self) -> f64 {
        self.head.as_ref().map_or(0.0, |head| self.width * BAND_HEAD_ACROSS / head.width)
    }

    /// The radius the line of a band turns on, pixels: its inner side rounded by `BAND_INNER_RADIUS`.
    pub fn turn_radius(&self) -> f64 {
        self.half_extent() + BAND_INNER_RADIUS
    }

    /// The length of the head along the band, pixels.
    pub fn head_length(&self) -> f64 {
        self.head.as_ref().map_or(0.0, |head| head.length * self.head_unit())
    }

    /// From the middle of the band to the outer side of its outline, pixels.
    pub fn half_extent(&self) -> f64 {
        self.width / 2.0 + BAND_OUTLINE
    }

    /// From the middle of the band to the outer side of the outline of its head, pixels; of the band without a head.
    pub fn head_half_extent(&self) -> f64 {
        match self.head {
            Some(_) => self.width * BAND_HEAD_ACROSS / 2.0 + BAND_OUTLINE,
            None => self.half_extent(),
        }
    }

    /// The width of the outline pass: the band and its outline on both sides, pixels.
    pub fn outer_width(&self) -> f64 {
        self.width + 2.0 * BAND_OUTLINE
    }
}

/// The share of its reach the curve of a corner may run under a head: where the line ends on the flat tail of the
/// curve, the head turns from its last piece by two degrees at most.
pub(crate) const HEAD_TILT: f64 = 0.15;

/// How long the last piece of a band must be past a turn, pixels, for the corner before it to turn on the band's
/// radius and end its curve at the back of its head, the tail of the curve aside: a curve that ran on under the head
/// would meet its back off its middle and aslant. A band without a head turns on its last piece alone.
pub(crate) fn band_turn_room(band: &BandShape) -> f64 {
    let reach = band.turn_radius() * SMOOTH_EXTENT;
    reach + (band_head_back(band) - HEAD_TILT * reach).max(0.0)
}

/// How far back from the end of a band's line the outline of the back of its head reaches, pixels.
pub(crate) fn band_head_back(band: &BandShape) -> f64 {
    match band.head {
        Some(_) => ARROW_TIP_GAP + BAND_OUTLINE + band.head_length() + BAND_OUTLINE,
        None => 0.0,
    }
}

/// What the routing keeps for a band, rails: `reach` — the rails beside its line on each side no line of another
/// group runs along or turns on, the outline and the usual gap of a line held; `head` — the least length of its last
/// piece, which holds the whole head, its point off the border by the outline; `half` — from its middle to the outer side of its outline, and `head_half` — of
/// its head; `width` — the band without its outline, which holds a label inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandRails {
    pub reach: i32,
    pub head: i32,
    pub half: f64,
    pub head_half: f64,
    pub width: f64,
}

/// The band of every relation, by relation, as the routing keeps it; empty when no relation is a band.
pub fn band_rails(spec: &DiagramSpec, types: &NodeTypes, rail_pixels: f64) -> Vec<Option<BandRails>> {
    let bands: Vec<Option<BandRails>> = (0..spec.relations.len())
        .map(|index| {
            let band = relation_look(spec, index, types)?.band?;
            // The point of the head stands off the border by the outline, and the back of the head off the band that
            // turns into the last piece by half its body and outline, so the body's outline never runs into the
            // head. A band without a head ends flush.
            let head = band.head.as_ref().map(|_| band.head_length() + ARROW_TIP_GAP + BAND_OUTLINE + band.half_extent());
            let rails = |pixels: f64| (pixels / rail_pixels).ceil() as i32;
            Some(BandRails {
                reach: rails(band.half_extent()),
                head: head.map_or(0, rails),
                half: band.half_extent() / rail_pixels,
                head_half: band.head_half_extent() / rail_pixels,
                width: band.width / rail_pixels,
            })
        })
        .collect();
    if bands.iter().all(Option::is_none) {
        return Vec::new();
    }
    bands
}

/// The fill of a band in the light and the dark theme: the fill of the nodes of its type.
pub fn band_fills(kind: &str) -> [String; 2] {
    [format!("var(--{kind}-fill)"), format!("var(--{kind}-fill)")]
}

/// The colour of the lines of a type in the light and the dark theme: its own — `color_dark` in the dark theme, else
/// `color` —, else the border of its nodes for a band, else the colour of every relation.
pub fn line_colours(kind: &str, look: &RelationLook) -> [String; 2] {
    let fallback = match look.band {
        Some(_) => format!("var(--{kind}-stroke)"),
        None => RELATION_COLOUR.to_string(),
    };
    let light = look.color.clone().unwrap_or(fallback);
    [light.clone(), look.color_dark.clone().unwrap_or(light)]
}

/// The room the heads of every relation take along its line, rails, at its start and at its end: a head takes at least
/// the room of the arrowhead of every relation, `arrow_rails`, a longer one its own length. Empty when no relation has
/// a look: the room of the arrowhead at the end of every line.
pub fn head_rails(spec: &DiagramSpec, types: &NodeTypes, rail_pixels: f64, arrow_rails: f64) -> Vec<[f64; 2]> {
    let looks: Vec<Option<LineLook>> =
        (0..spec.relations.len()).map(|index| relation_look(spec, index, types)).collect();
    if looks.iter().all(Option::is_none) {
        return Vec::new();
    }
    looks
        .iter()
        .map(|look| match look {
            None => [0.0, arrow_rails],
            Some(look) => {
                let reach = look.head_reach();
                let heads = [look.start.is_some(), look.end.is_some()];
                // A band has its own head at the end alone, none at its start.
                let heads = if look.band.is_some() { [false, reach[1] > 0.0] } else { heads };
                [0, 1].map(|end| match heads[end] {
                    true => arrow_rails.max(reach[end] / rail_pixels),
                    false => 0.0,
                })
            }
        })
        .collect()
}

/// The box every drawn head of a relation takes at its start and its end, rails, in relation order: along the line
/// from its end, and across it on each side, the stroke of the head included. A relation without a look has the
/// arrowhead of every relation at its end; zero for an end without a head and for a band, whose head is drawn apart.
pub fn head_extents(spec: &DiagramSpec, types: &NodeTypes, rail_pixels: f64) -> Vec<[[f64; 2]; 2]> {
    let box_of = |head: &Head, width: f64| {
        let bleed = head.bleed();
        [(head.length + bleed) * width / rail_pixels, (head.width / 2.0 + bleed) * width / rail_pixels]
    };
    (0..spec.relations.len())
        .map(|index| match relation_look(spec, index, types) {
            Some(look) if look.band.is_some() => [[0.0; 2]; 2],
            Some(look) => [&look.start, &look.end].map(|head| head.as_ref().map_or([0.0; 2], |head| box_of(head, look.width))),
            None => [[0.0; 2], head(DEFAULT_END).map_or([0.0; 2], |head| box_of(&head, RELATION_WIDTH))],
        })
        .collect()
}

/// The room the heads of a relation take along its line at its start and at its end, pixels: from the border to the
/// back of the head, its stroke included. A relation without a look has the arrowhead of every relation at its end.
pub fn relation_head_reach(spec: &DiagramSpec, index: usize, types: &NodeTypes) -> [f64; 2] {
    let reach = |head: &Head, width: f64| (head.length + head.bleed()) * width;
    match relation_look(spec, index, types) {
        Some(look) if look.band.is_some() => look.head_reach(),
        Some(look) => [&look.start, &look.end].map(|head| head.as_ref().map_or(0.0, |head| reach(head, look.width))),
        None => [0.0, head(DEFAULT_END).map_or(0.0, |head| reach(&head, RELATION_WIDTH))],
    }
}

/// What decides whether two relations may share a trunk or a port: the colours, the width and the line of their
/// look, and the heads at both ends. A relation without a type has the look of every relation, in its own line:
/// it is never one look with a typed relation. Relations without a key are drawn as every relation and share.
#[derive(Debug, Clone, PartialEq)]
pub struct LineKey {
    untyped: bool,
    colours: [String; 2],
    width: f64,
    line: LineStyle,
    heads: [String; 2],
    /// A band: its width and its fill per theme.
    band: Option<(f64, [String; 2])>,
}

impl LineKey {
    /// The look of a band.
    pub fn is_band(&self) -> bool {
        self.band.is_some()
    }

    /// Two relations of a fan out of one node or into one node share its trunk, its port and its stroke: they are drawn
    /// alike (`drawn_alike`) — both heads, not only the one at the hub: two relations of different types merged into
    /// one stroke are one look or a defect, and a classic and an open arrow are not one look. The way of the fan
    /// (`_outgoing`) no longer matters.
    pub fn compatible(first: &Option<LineKey>, second: &Option<LineKey>, _outgoing: bool) -> bool {
        match (first, second) {
            (None, None) => true,
            (Some(a), Some(b)) => a.untyped == b.untyped && LineKey::drawn_alike(first, second),
            _ => false,
        }
    }

    /// Two relations drawn alike: the same colours, width, line and heads at both ends — a band the same band —,
    /// whether the look is written on the relation or given by its type. Ends of two looks at one port are two blocks
    /// of the port plan, never one point.
    pub fn drawn_alike(first: &Option<LineKey>, second: &Option<LineKey>) -> bool {
        match (first, second) {
            (None, None) => true,
            (Some(first), Some(second)) => {
                first.colours == second.colours && first.width == second.width && first.line == second.line && first.heads == second.heads && first.band == second.band
            }
            _ => false,
        }
    }
}

/// The key of every relation of a spec, in the order of the relations: none for a relation drawn as every relation.
/// A relation without a type in a line of its own, dashed or dotted, has a key: its look is not that of every
/// relation.
pub fn line_keys(spec: &DiagramSpec, types: &NodeTypes) -> Vec<Option<LineKey>> {
    (0..spec.relations.len())
        .map(|index| {
            let Some(kind) = relation_kind(spec, index, types) else {
                let line = spec.relations[index].line.filter(|line| *line != LineStyle::Solid)?;
                return Some(LineKey {
                    untyped: true,
                    colours: [RELATION_COLOUR.to_string(), RELATION_COLOUR.to_string()],
                    width: RELATION_WIDTH,
                    line,
                    heads: [NO_HEAD.to_string(), DEFAULT_END.to_string()],
                    band: None,
                });
            };
            let look = types[&kind].relation()?;
            let drawn = LineLook::of(&kind, &types[&kind])?;
            let name = |head: &Option<Head>| head.as_ref().map_or(NO_HEAD.to_string(), |head| head.name.clone());
            Some(LineKey {
                untyped: false,
                colours: line_colours(&kind, look),
                width: drawn.width,
                line: relation_line(spec, index, types),
                heads: [name(&drawn.start), name(&drawn.end)],
                band: look.band.map(|width| (width, band_fills(&kind))),
            })
        })
        .collect()
}

/// The catalogue of the heads of relation lines.
const HEADS_TOML: &str = include_str!("../assets/heads.toml");

/// The name of the head that draws nothing.
pub const NO_HEAD: &str = "none";
/// The head at the end of a line whose type names none: today's arrow.
pub const DEFAULT_END: &str = "classic";
/// The suffix of the empty variant of a head with an inside.
const EMPTY_SUFFIX: &str = "-empty";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Paint {
    Fill,
    Stroke,
}

/// A head of the catalogue, in units of the width of its line.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogueHead {
    name: String,
    #[allow(dead_code)]
    family: String,
    length: f64,
    width: f64,
    path: String,
    paint: Paint,
    cut: f64,
    #[serde(default)]
    empty: Option<f64>,
    drawio: String,
    drawio_size: f64,
    #[serde(default)]
    drawio_empty_size: Option<f64>,
}

#[derive(Deserialize)]
struct Catalogue {
    head: Vec<CatalogueHead>,
}

fn catalogue() -> &'static [CatalogueHead] {
    static HEADS: OnceLock<Vec<CatalogueHead>> = OnceLock::new();
    HEADS.get_or_init(|| {
        toml::from_str::<Catalogue>(HEADS_TOML).expect("assets/heads.toml: the built-in head catalogue").head
    })
}

/// The stroke of a head of strokes, in units of the line width.
const HEAD_STROKE: f64 = 1.0;

/// A head as a line draws it: its outline in its box, painted solid or in strokes, and where the line stops.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub name: String,
    /// Along the line and across it, in units of the line width.
    pub length: f64,
    pub width: f64,
    pub path: String,
    pub filled: bool,
    /// How far from the point the line stops, in units of the line width.
    pub cut: f64,
    /// The name of the same head among draw.io's arrows.
    drawio: String,
    /// The size draw.io gives the same head, in units of the line width: as long along the line as this one.
    drawio_size: f64,
}

impl Head {
    /// The head draws something: every head but `none`.
    pub fn drawn(&self) -> bool {
        !self.path.is_empty()
    }

    /// How far the drawn head reaches past its box on every side, in units of the line width: half the stroke of a
    /// head of strokes, nothing for a solid one.
    pub fn bleed(&self) -> f64 {
        if self.filled { 0.0 } else { HEAD_STROKE / 2.0 }
    }

    /// The name of this head among draw.io's arrows; an empty variant is the same head with `filled` false.
    pub fn drawio(&self) -> &str {
        &self.drawio
    }

    /// The size draw.io draws this head at, in units of the line width: as long along the line as this one.
    pub fn drawio_size(&self) -> f64 {
        self.drawio_size
    }

    /// The id of the marker of this head in the colour of `kind`.
    pub fn marker_id(&self, kind: &str) -> String {
        format!("head-{}-{kind}", self.name)
    }

    /// The marker of this head in the colour of `kind`: the point on the end of the line it is set on, turned along
    /// the line at the end and against it at the start. A solid head takes the class `hf-<kind>`, strokes the class
    /// `hs-<kind>`.
    pub fn marker(&self, kind: &str) -> String {
        let number = crate::text::number;
        let paint = match self.filled {
            true => format!(r#"class="hf-{kind}""#),
            false => format!(r#"class="hs-{kind}" stroke-width="{}" stroke-linejoin="round""#, number(HEAD_STROKE)),
        };
        format!(
            r#"<marker id="{}" markerWidth="{}" markerHeight="{}" refX="{}" refY="{}" orient="auto-start-reverse" overflow="visible"><path d="{}" {paint}/></marker>"#,
            self.marker_id(kind),
            number(self.length),
            number(self.width),
            number(self.length - self.cut),
            number(self.width / 2.0),
            self.path
        )
    }
}

/// The head of a name: a head of the catalogue, or the empty variant `<name>-empty` of one with an inside.
pub fn head(name: &str) -> Option<Head> {
    let heads = catalogue();
    if let Some(found) = heads.iter().find(|head| head.name == name) {
        return Some(Head {
            name: found.name.clone(),
            length: found.length,
            width: found.width,
            path: found.path.clone(),
            filled: found.paint == Paint::Fill,
            cut: found.cut,
            drawio: found.drawio.clone(),
            drawio_size: found.drawio_size,
        });
    }
    let base = name.strip_suffix(EMPTY_SUFFIX)?;
    let found = heads.iter().find(|head| head.name == base)?;
    Some(Head {
        name: name.to_string(),
        length: found.length,
        width: found.width,
        path: found.path.clone(),
        filled: false,
        cut: found.empty?,
        drawio: found.drawio.clone(),
        drawio_size: found.drawio_empty_size?,
    })
}

/// Every name a type may give, in the order of the catalogue, each empty variant after its head.
pub fn head_names() -> Vec<String> {
    catalogue()
        .iter()
        .flat_map(|head| std::iter::once(head.name.clone()).chain(head.empty.map(|_| format!("{}{EMPTY_SUFFIX}", head.name))))
        .collect()
}

/// Node box: the radius of its smooth corners and the width of its border.
pub(crate) const NODE_CORNER_RADIUS: f64 = 6.0;

/// How far from each end of a side of a box `width` by `height` its smooth corner of `radius` reaches along the side,
/// pixels: the straight part of the side lies between. Of a corner of a line, the two pieces it joins.
pub(crate) fn corner_extent(radius: f64, width: f64, height: f64) -> f64 {
    (radius * SMOOTH_EXTENT).min(width / 2.0).min(height / 2.0)
}

/// The head of the arrow of a step, as the renderer draws it: its length along the line and its height across
/// it. It grows with the line, more slowly than the line; it is half as long as it is high.
pub fn arrow_head(model: &crate::settings::SequenceSettings) -> [f64; 2] {
    let size = (15.0 * (model.step_width_pixels / 1.5).sqrt()).round();
    [(size / 2.0).round(), (size * 0.7).round()]
}

/// Smooth corner: the curve starts SMOOTH_EXTENT radii from the vertex and its handles reach SMOOTH_HANDLE of that
/// distance from the vertex — the straight side flows into the turn without a jump in curvature.
pub(crate) const SMOOTH_EXTENT: f64 = 1.6;

pub(crate) const SMOOTH_HANDLE: f64 = 0.2;

/// A straight line piece as a rectangle half a stroke wide on each side.
pub(crate) fn line_rect(start: [f64; 2], end: [f64; 2]) -> Area {
    piece_area(start, end, HALF_STROKE)
}

/// Half the stroke of a plain line, pixels.
pub(crate) const HALF_STROKE: f64 = 0.75;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::tests::spec_from_json;
    use crate::drawing::styles::STYLE_CSS;
    use crate::text::number;

    fn types() -> NodeTypes {
        crate::project::tests::home().node_types(None).unwrap()
    }

    fn merged(spec: &DiagramSpec) -> Result<NodeTypes, String> {
        merged_types(&types(), spec, Path::new("."))
    }

    const NODES: &str = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B","type":"database"},{"id":"c","name":"C"}]"#;

    /// The standard relation types of a data model: one per unordered pair of the four cardinalities of crow's foot
    /// notation, named er-<from>-<to>, each with the head of its cardinality at both ends, drawn from the catalogue,
    /// in the colour, the width and the line of every relation; in the legend after every type of a node.
    #[test]
    fn every_standard_er_type_resolves_to_its_heads() {
        let types = types();
        let ends = [("1", "er-mandatory-one"), ("01", "er-zero-one"), ("1n", "er-one-many"), ("0n", "er-zero-many")];
        let mut names = Vec::new();
        for (index, (from, start)) in ends.iter().enumerate() {
            for (to, end) in &ends[index..] {
                let name = format!("er-{from}-{to}");
                let style = types.get(&name).unwrap_or_else(|| panic!("{name}"));
                let look = style.relation().unwrap_or_else(|| panic!("{name}: a look"));
                assert_eq!([look.start.as_deref(), look.end.as_deref()], [Some(*start), Some(*end)], "{name}");
                assert!([start, end].iter().all(|head| super::head(head).is_some_and(|head| head.drawn())), "{name}");
                let line = LineLook::of(&name, style).unwrap();
                assert!(line.start.is_some() && line.end.is_some() && line.band.is_none() && line.width == RELATION_WIDTH, "{name}");
                assert!(look.color.is_none() && look.line.is_none(), "{name}: the colour and the line of every relation");
                names.push(name);
            }
        }
        assert_eq!(names.len(), 10);
        assert_eq!(types.keys().filter(|kind| kind.starts_with("er-")).count(), names.len());
        let orders: Vec<i32> = names.iter().map(|name| types[name].order).collect();
        assert!(orders.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(types.iter().filter(|(kind, _)| !kind.starts_with("er-")).all(|(_, style)| style.order < orders[0]));
    }

    #[test]
    fn a_spec_adds_types_and_overrides_the_fields_it_names() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{"data":{{"legend":"Data","color":"#2563eb"}},"backend":{{"legend":"Server","width":2}}}}}}"##
        ));
        let types = merged(&spec).unwrap();
        let data = &types["data"];
        assert_eq!(data.legend, "Data");
        assert_eq!(data.relation().unwrap().color.as_deref(), Some("#2563eb"));
        // A new type stands after every type of the engine, without an icon, in the colours of the default type.
        assert!(types.values().filter(|style| style.legend != "Data").all(|style| style.order < data.order));
        assert_eq!(data.icon_svg, "");
        assert_eq!(data.light, types["backend"].light);
        // A known type keeps what the spec does not name.
        assert_eq!(types["backend"].legend, "Server");
        assert_eq!(types["backend"].light.stroke, "#059669");
        assert_eq!(types["backend"].relation().unwrap().width, Some(2.0));
        assert!(types["frontend"].relation().is_none());
        assert_eq!(types["frontend"], super::tests::types()["frontend"]);
    }

    #[test]
    fn a_wrong_type_stops_the_drawing_with_its_name() {
        let error = |types: &str| merged(&spec_from_json(&format!(r#"{{{NODES},"types":{types}}}"#))).unwrap_err();
        assert!(error(r#"{"data":{"legend":"Data","end":"arrow"}}"#).starts_with(r#"type "data": unknown head "arrow"; heads: none, classic"#));
        assert_eq!(error(r#"{"flow":{"legend":"Flow","start":"dash","band":14}}"#), r#"type "flow": a band has no head at its start"#);
        assert_eq!(error(r#"{"data":{"legend":"Data","color_dark":"red;}"}}"#), r#"type "data": colour "red;}" is not a colour"#);
        assert_eq!(error(r#"{"flow":{"legend":"Flow","band":0}}"#), r#"type "flow": width 0 is not a positive number of pixels"#);
        // The look of the relations stands in the type itself: an unknown field is an error.
        assert!(error(r#"{"backend":{"colour":"red"}}"#)
            .starts_with(r#"type "backend": unknown field "colour"; fields: legend, order, icon, light, dark, color, color_dark, width, line, start, end, band, shape, padding, text, css, id, name"#));
        assert_eq!(error(r#"{"backend":{"icon_svg":"<g/>"}}"#), r#"type "backend": a type names its icon by "icon", a file beside the spec"#);
        let unknown = spec_from_json(&format!(r#"{{{NODES},"relations":[{{"from":"a","to":"b","type":"money"}}]}}"#));
        assert_eq!(check_relations(&unknown, &types()).unwrap_err(), r#"relation a → b: unknown type "money""#);
    }

    #[test]
    fn a_relation_takes_its_own_type_else_its_source_s() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{"data":{{"legend":"Data","line":"dashed"}},"database":{{"color":"#7c3aed"}}}},
            "relations":[{{"from":"a","to":"b","type":"data"}},{{"from":"b","to":"c"}},{{"from":"a","to":"c"}},{{"from":"a","to":"b","type":"data","line":"dotted"}}]}}"##
        ));
        let types = merged(&spec).unwrap();
        let kinds: Vec<Option<String>> = (0..4).map(|index| relation_kind(&spec, index, &types)).collect();
        assert_eq!(kinds, [Some("data".into()), Some("database".into()), None, Some("data".into())]);
        // The relation's own line wins over its type's.
        let lines: Vec<LineStyle> = (0..4).map(|index| relation_line(&spec, index, &types)).collect();
        assert_eq!(lines, [LineStyle::Dashed, LineStyle::Solid, LineStyle::Solid, LineStyle::Dotted]);
    }

    #[test]
    fn a_look_draws_its_heads_and_compatible_lines_share_a_trunk() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{
                "data":{{"legend":"Data","color":"#2563eb"}},
                "ask":{{"legend":"Ask","color":"#2563eb","end":"open"}},
                "ref":{{"legend":"Ref","start":"er-one","end":"er-zero-many","width":2}}}},
            "relations":[{{"from":"a","to":"b","type":"data"}},{{"from":"a","to":"c","type":"ask"}},{{"from":"a","to":"c","type":"ref"}},{{"from":"a","to":"b"}},{{"from":"c","to":"b"}}]}}"##
        ));
        let types = merged(&spec).unwrap();
        let reference = LineLook::of("ref", &types["ref"]).unwrap();
        assert_eq!(reference.width, 2.0);
        assert_eq!(reference.start.as_ref().unwrap().name, "er-one");
        assert_eq!(reference.head_reach(), [7.6, 16.4]);
        let data = LineLook::of("data", &types["data"]).unwrap();
        assert_eq!((data.width, data.start.is_none(), data.end.as_ref().unwrap().name.as_str()), (RELATION_WIDTH, true, "classic"));
        assert_eq!(line_colours("ref", types["ref"].relation().unwrap()), ["var(--arrow)", "var(--arrow)"]);
        let keys = line_keys(&spec, &types);
        // Lines share a trunk drawn alike only: heads that differ at either end, out of one node or into it, part them.
        assert!(!LineKey::compatible(&keys[0], &keys[1], true));
        assert!(!LineKey::compatible(&keys[0], &keys[1], false));
        assert!(!LineKey::compatible(&keys[0], &keys[2], true));
        assert!(!LineKey::compatible(&keys[0], &keys[3], true));
        assert!(LineKey::compatible(&keys[3], &keys[4], false));
    }

    /// A relation without a type in a line of its own is a look of its own: it shares with a relation of the same line
    /// alone, never with a typed one; a solid line is the look of every relation.
    #[test]
    fn the_own_line_of_a_relation_without_a_type_is_its_look() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{"data":{{"legend":"Data","line":"dotted"}}}},
            "relations":[{{"from":"a","to":"b"}},{{"from":"c","to":"b","line":"dotted"}},{{"from":"a","to":"c","line":"dotted"}},
                {{"from":"b","to":"c","line":"solid"}},{{"from":"b","to":"a","type":"data"}}]}}"##
        ));
        let types = merged(&spec).unwrap();
        let keys = line_keys(&spec, &types);
        assert!(keys[0].is_none() && keys[3].is_none());
        assert!(!LineKey::compatible(&keys[0], &keys[1], false) && LineKey::compatible(&keys[0], &keys[3], false));
        assert!(LineKey::compatible(&keys[1], &keys[2], false) && !LineKey::compatible(&keys[2], &keys[4], true));
    }

    #[test]
    fn incompatible_relations_of_a_fan_keep_the_fan_on_lines_of_their_own() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{
                "data":{{"legend":"Data","color":"#2563eb"}},
                "ask":{{"legend":"Ask","color":"#2563eb","end":"open"}},
                "money":{{"legend":"Money","color":"#16a34a"}}}},
            "fans":[{{"id":"out"}},{{"id":"plain"}}],
            "relations":[{{"from":"a","to":"b","type":"data","fan":"out"}},{{"from":"a","to":"c","type":"ask","fan":"out"}},
                {{"from":"a","to":"b","type":"money","fan":"out"}},{{"from":"b","to":"a","fan":"plain"}},{{"from":"b","to":"c","fan":"plain"}}]}}"##
        ));
        let types = merged(&spec).unwrap();
        let mut graph = crate::graph::DiagramGraph::from_spec(&spec).unwrap();
        let before: Vec<u32> = graph.edges.iter().map(|edge| edge.group).collect();
        graph.separate_incompatible(&line_keys(&spec, &types));
        let groups: Vec<u32> = graph.edges.iter().map(|edge| edge.group).collect();
        // Data and ask differ at their far ends: two looks, lines of their own on the fan's one trunk. Money is of
        // another colour: a line of its own too.
        assert_ne!(groups[0], groups[1]);
        assert_ne!(groups[0], groups[2]);
        assert!((0..3).all(|edge| graph.trunk_group(edge) == graph.trunk_group(0)));
        assert!(graph.edges[..3].iter().all(|edge| edge.fan == Some(0)));
        assert!(!graph.fans[0].blockable);
        // A fan of relations without a look stays as it was.
        assert_eq!(groups[3..], before[3..]);
    }

    #[test]
    fn a_band_takes_the_colours_of_its_type_its_rails_and_its_fill_in_its_key() {
        let spec = spec_from_json(&format!(
            r##"{{{NODES},"types":{{
                "flow":{{"legend":"Flow","band":14}},
                "blue":{{"legend":"Blue","band":14,"light":{{"fill":"#dbeafe","stroke":"#2563eb"}},"dark":{{"fill":"#1e3a5f","stroke":"#60a5fa"}}}},
                "tip":{{"legend":"Tip","band":14,"end":"none"}}}},
            "relations":[{{"from":"a","to":"b","type":"flow"}},{{"from":"a","to":"c","type":"flow"}},{{"from":"a","to":"b","type":"blue"}},
                {{"from":"b","to":"c"}},{{"from":"c","to":"a","type":"tip"}}]}}"##
        ));
        let types = merged(&spec).unwrap();
        let flow = LineLook::of("flow", &types["flow"]).unwrap();
        let band = flow.band.as_ref().unwrap();
        // The block head is twice as wide as the band and as long as the band is wide.
        assert_eq!((band.head_length(), band.half_extent(), band.outer_width()), (14.0, 8.5, 17.0));
        assert_eq!(flow.head_reach(), [0.0, 14.0]);
        // A band takes the fill and the border of the nodes of its type; a colour of the type wins over the border.
        let flow_look = types["flow"].relation().unwrap();
        assert_eq!(line_colours("flow", flow_look), ["var(--flow-stroke)", "var(--flow-stroke)"]);
        assert_eq!(band_fills("flow"), ["var(--flow-fill)", "var(--flow-fill)"]);
        assert_eq!((types["blue"].light.fill.as_str(), types["blue"].dark.stroke.as_str()), ("#dbeafe", "#60a5fa"));
        let coloured = RelationLook { color: Some("#2563eb".into()), band: Some(14.0), ..Default::default() };
        assert_eq!(line_colours("blue", &coloured), ["#2563eb", "#2563eb"]);
        // Rails: the reach beside the band; the last piece holds the head and, past the bend before it, half the band.
        let rails = band_rails(&spec, &types, 12.0);
        assert_eq!(rails.len(), 5);
        let flow_rails = rails[0].unwrap();
        assert_eq!((flow_rails.reach, flow_rails.head), (1, 3));
        assert!(rails[3].is_none());
        assert_eq!(rails[4].unwrap().head, 0, "a band without a head ends flush");
        // Two bands of one type share a trunk; a band and a band of another type do not.
        let keys = line_keys(&spec, &types);
        assert!(LineKey::compatible(&keys[0], &keys[1], true));
        assert!(!LineKey::compatible(&keys[0], &keys[2], true));
        assert!(!LineKey::compatible(&keys[0], &keys[3], true));
        // A spec without bands: no band rails.
        let plain = spec_from_json(&format!(r#"{{{NODES},"relations":[{{"from":"a","to":"b"}}]}}"#));
        assert!(band_rails(&plain, &types, 12.0).is_empty());
    }

    /// The dash patterns the engine counts are those of the style sheet.
    #[test]
    fn the_dash_table_is_the_style_sheet() {
        for (rule, [dash, gap]) in [
            ("svg path.line-dashed {", DASHED_RELATION),
            ("svg .line-dotted {", DOTTED_RELATION),
            (".a-security {", SECURITY_RELATION),
        ] {
            let line = STYLE_CSS.lines().find(|line| line.starts_with(rule)).expect(rule);
            assert!(line.contains(&format!("stroke-dasharray: {}, {};", number(dash), number(gap))), "{line}");
        }
    }


    /// The names of the catalogue as the format of the spec lists them.
    const LISTED: [&str; 26] = [
        "none", "classic", "classic-thin", "open", "open-thin", "block", "block-thin", "half", "open-half", "double-block",
        "oval", "circle", "diamond", "diamond-thin", "box", "half-circle", "circle-plus", "dash", "cross", "base-dash",
        "er-one", "er-mandatory-one", "er-many", "er-one-many", "er-zero-one", "er-zero-many",
    ];

    #[test]
    fn every_listed_head_loads_and_a_shape_with_an_inside_has_its_empty_variant() {
        for name in LISTED {
            let head = head(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(head.drawn(), name != NO_HEAD, "{name}");
            assert!(head.cut <= head.length, "{name}");
        }
        for name in ["classic", "block", "diamond", "circle", "box", "oval", "double-block", "half", "classic-thin", "block-thin", "diamond-thin"] {
            let empty = head(&format!("{name}-empty")).unwrap();
            assert!(!empty.filled);
            assert_eq!(empty.cut, empty.length, "{name}: the line stops at the back of an empty head");
        }
        // Strokes have no inside to empty, and a name outside the catalogue is no head.
        assert!(head("open-empty").is_none());
        assert!(head("er-one-empty").is_none());
        assert!(head("arrow").is_none());
        assert_eq!(head_names().len(), LISTED.len() + 11);
    }

    /// The arrows of draw.io: a name outside them draws nothing there, without an error.
    const DRAWIO: [&str; 26] = [
        "classic", "classicThin", "open", "openThin", "block", "blockThin", "async", "openAsync", "doubleBlock", "oval",
        "circle", "diamond", "diamondThin", "box", "halfCircle", "circlePlus", "dash", "cross", "baseDash", "ERone",
        "ERmandOne", "ERmany", "ERoneToMany", "ERzeroToOne", "ERzeroToMany", "none",
    ];

    #[test]
    fn every_head_has_a_name_among_the_arrows_of_drawio() {
        for name in head_names() {
            let head = head(&name).unwrap();
            assert!(DRAWIO.contains(&head.drawio()), "{name}: {}", head.drawio());
        }
        assert_eq!(head(DEFAULT_END).unwrap().drawio(), "classic");
        assert_eq!(head("block-empty").unwrap().drawio(), "block");
        // Every drawn head has a size in draw.io, an empty variant its own.
        for name in head_names() {
            let head = head(&name).unwrap();
            assert_eq!(head.drawio_size() > 0.0, head.drawn(), "{name}");
        }
        assert!(head("classic-empty").unwrap().drawio_size() > head(DEFAULT_END).unwrap().drawio_size());
    }

    #[test]
    fn classic_is_the_arrow_of_today() {
        let classic = head(DEFAULT_END).unwrap();
        assert!(classic.filled);
        // The polygon `0 0, 5 3.5, 0 7` of every relation, its point one unit beyond the end of the line.
        assert_eq!(classic.path, "M0 0 L5 3.5 L0 7 Z");
        assert_eq!([classic.length, classic.width, classic.length - classic.cut], [5.0, 7.0, 1.0]);
        assert_eq!(
            classic.marker("data"),
            r#"<marker id="head-classic-data" markerWidth="5" markerHeight="7" refX="1" refY="3.5" orient="auto-start-reverse" overflow="visible"><path d="M0 0 L5 3.5 L0 7 Z" class="hf-data"/></marker>"#
        );
    }
}
