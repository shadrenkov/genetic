//! Diagram geometry in pixels: compacted layout + spec → everything visible in the picture.
//! Node rectangles and their line fonts, frames and title positions, relation polylines port to port,
//! relation label plates, legend and canvas. The renderer (svg.rs) computes none of this.

use crate::compaction::CompactedLayout;
use crate::files::{
    EdgeGeometry, EdgeLabelGeometry, FrameGeometry, GEOMETRY_FORMAT_VERSION, GeometryFile, HintGeometry, HintRule,
    LegendGeometry, LegendItemGeometry, NodeGeometry, PictureGeometry, TableGeometry, TextBoxGeometry, TrunkGeometry,
};
use crate::hints;
use crate::graph::DiagramGraph;
use crate::settings::RenderSettings;
use crate::sizes::RailSizes;
use crate::spec::{DiagramSpec, SpecNode};
use crate::text::{self, NodeText};

pub(crate) fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn build_geometry(
    spec: &DiagramSpec,
    spec_hash: &str,
    graph: &DiagramGraph,
    layout: &CompactedLayout,
    sizes: &RailSizes,
    settings: &RenderSettings,
) -> Result<GeometryFile, String> {
    let pixels = |rails: f64| round(rails * sizes.rail_pixels);
    check_types(spec, settings)?;
    let nodes: Vec<NodeGeometry> = spec
        .nodes
        .iter()
        .zip(&layout.node_boxes)
        .map(|(node, node_box)| {
            let (x, y) = (pixels(node_box.x0), pixels(node_box.y0));
            let width = pixels(node_box.x1) - x;
            // The texts and the picture stand in the first cell of a node, whatever its span.
            let height = pixels(node_box.y1) - y;
            let cell_height = match node.table.is_empty() {
                true => height,
                false => height.min(pixels(sizes.node_height as f64)),
            };
            node_geometry(node, x, y, width, height, cell_height, sizes.name_fit)
        })
        .collect();

    let mut frames: Vec<FrameGeometry> = layout
        .frames
        .iter()
        .map(|frame| {
            let container = &graph.containers[frame.container];
            let (x, y) = (pixels(frame.x0), pixels(frame.y0));
            FrameGeometry {
                id: container.id.clone(),
                label: container.label.clone(),
                depth: container.nesting_height,
                x,
                y,
                width: pixels(frame.x1) - x,
                height: pixels(frame.y1) - y,
                title: TextBoxGeometry {
                    x: pixels(frame.title.x0),
                    y: pixels(frame.title.y0),
                    width: pixels(frame.title.width),
                    height: pixels(frame.title.height),
                    size: text::FRAME_TITLE_FONT,
                },
                href: spec.containers[frame.container].href.clone(),
                frame_type: spec.containers[frame.container].container_type.clone(),
                line: container.line,
                steps: Vec::new(),
            }
        })
        .collect();
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));

    // Labels: a relation's own label; a fan's shared label goes on one fan relation without its own label.
    let mut label_of_edge: Vec<Option<EdgeLabelGeometry>> = vec![None; graph.edges.len()];
    let mut notes = Vec::new();
    for label in &layout.labels {
        let mut edge = label.edge;
        if let Some(fan) = label.fan {
            let free = std::iter::once(label.edge)
                .chain(graph.fans[fan].edges.iter().copied())
                .find(|&candidate| {
                    !graph.edges[candidate].has_label() && label_of_edge[candidate].is_none()
                });
            match free {
                Some(free) => edge = free,
                None => {
                    notes.push(format!(
                        "shared label of fan {} not placed: every relation of the fan has its own label",
                        graph.fans[fan].id
                    ));
                    continue;
                }
            }
        }
        let b = label.label_box;
        let (x, y) = (pixels(b.x0), pixels(b.y0));
        label_of_edge[edge] = Some(EdgeLabelGeometry {
            text: label.lines.join("\n"),
            technology: label.technology.clone(),
            step_badge: sizes.step_badges
                && label.lines.first().is_some_and(|line| text::step_number(line).is_some()),
            text_box: TextBoxGeometry {
                x,
                y,
                width: pixels(b.x1) - x,
                height: pixels(b.y1) - y,
                size: text::EDGE_LABEL_FONT,
            },
        });
    }
    let edges: Vec<EdgeGeometry> = graph
        .edges
        .iter()
        .enumerate()
        .map(|(index, edge)| {
            let points = if layout.route_points[index].len() >= 2 {
                layout.route_points[index].clone()
            } else {
                fallback_route(
                    &layout.node_boxes[edge.source],
                    &layout.node_boxes[edge.target],
                )
            };
            Ok(EdgeGeometry {
                id: edge.id.clone(),
                from: graph.nodes[edge.source].id.clone(),
                to: graph.nodes[edge.target].id.clone(),
                variant: "default".to_string(),
                line: spec.relations[index].line.unwrap_or_default(),
                points: points
                    .iter()
                    .map(|&(x, y)| [pixels(x), pixels(y)])
                    .collect(),
                label: label_of_edge[index].take(),
                href: spec.relations[index].href.clone(),
                primary: edge.primary,
                signal: spec.relations[index].signal.clone(),
                reply: spec.relations[index].reply.clone(),
                hint: None,
            })
        })
        .collect::<Result<_, String>>()?;

    let hints = HintScene { label_room: HINT_SIGN_LABEL, ..HintScene::default() };
    finish_geometry(spec, spec_hash, nodes, frames, edges, Vec::new(), settings, notes, &hints)
}

/// Every type of a node and of a typed container is defined in node.types.toml.
pub(crate) fn check_types(spec: &DiagramSpec, settings: &RenderSettings) -> Result<(), String> {
    for node in &spec.nodes {
        if !settings.node_types.contains_key(&node.node_type) {
            return Err(format!(
                "node {}: type \"{}\" is not defined in node.types.toml; known types: {}",
                node.id,
                node.node_type,
                settings
                    .node_types
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    for container in &spec.containers {
        if let Some(container_type) = &container.container_type
            && !settings.node_types.contains_key(container_type)
        {
            return Err(format!(
                "container {}: type \"{}\" is not defined in node.types.toml; known types: {}",
                container.id,
                container_type,
                settings
                    .node_types
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    Ok(())
}

/// A node in its rectangle: the lines of its text with their fonts, its picture, its table. `cell_height` is the
/// height of the part that holds the texts and the picture — the whole node, or its first cell when a table makes
/// it taller. `name_fit` — the rule the common width was found by.
pub(crate) fn node_geometry(node: &SpecNode, x: f64, y: f64, width: f64, height: f64, cell_height: f64, name_fit: text::NameFit) -> NodeGeometry {
    let table = (!node.table.is_empty()).then(|| {
        let table = crate::sizes::node_table_layout(node, width, cell_height, name_fit);
        TableGeometry {
            top_height: table.top_height,
            columns: table.columns.iter().map(|&column| round(x + column)).collect(),
            y: round(y + table.top_height + text::NODE_TABLE_RULE_GAP + text::NODE_TABLE_FONT - 1.0),
            step: text::NODE_TABLE_LINE_STEP,
            size: text::NODE_TABLE_FONT,
            rows: table.rows,
        }
    });
    let picture = node.picture.as_ref().map(|name| PictureGeometry {
        name: name.clone(),
        x: x + text::NODE_PICTURE_PAD,
        y: y + text::NODE_PICTURE_PAD,
        size: text::picture_side(cell_height),
    });
    let lines = text::node_lines(
        &NodeText {
            name: &node.name,
            description: node.description.as_deref(),
            technology: node.technology.as_deref(),
            has_icon: node.icon.is_some(),
            has_picture: picture.is_some(),
        },
        match picture {
            Some(_) => text::width_beside_picture(width, cell_height),
            None => width,
        },
        name_fit,
    );
    NodeGeometry {
        id: node.id.clone(),
        node_type: node.node_type.clone(),
        x,
        y,
        width,
        height,
        name: lines.name,
        description: lines.description,
        technology: lines.technology,
        icon: node.icon.clone(),
        picture,
        href: node.href.clone(),
        line: node.line.unwrap_or_default(),
        corner: node.corner.clone(),
        table,
        volume: node.style.volume,
    }
}

/// Gives the tables of the nodes the columns of the diagram: shared edges where the texts let them be, and the
/// cells cut to those columns. The nodes of a diagram have one width; the tables are taken in the order of the
/// spec.
fn align_tables(spec: &DiagramSpec, nodes: &mut [NodeGeometry]) {
    let tabled: Vec<(usize, &SpecNode)> = spec
        .nodes
        .iter()
        .filter(|node| !node.table.is_empty())
        .filter_map(|node| {
            let position = nodes.iter().position(|placed| placed.id == node.id && placed.table.is_some())?;
            Some((position, node))
        })
        .collect();
    let Some(width) = tabled.first().map(|&(position, _)| nodes[position].width) else {
        return;
    };
    let tables: Vec<&[Vec<String>]> = tabled.iter().map(|(_, node)| node.table.as_slice()).collect();
    for (&(position, node), columns) in tabled.iter().zip(text::tables_columns(&tables, width)) {
        let x = nodes[position].x;
        if let Some(table) = &mut nodes[position].table {
            table.columns = columns.edges.iter().map(|&edge| round(x + edge)).collect();
            table.rows = text::table_rows(&node.table, &columns).0;
        }
    }
}

/// What the builder of a picture tells the placement of its hints beyond the relations, their nodes and frames.
#[derive(Default)]
pub(crate) struct HintScene {
    /// Lines the mark of a hint keeps away from, as from the line of another relation: the trunks of a sequence.
    pub lines: Vec<Vec<[f64; 2]>>,
    /// What a hint block keeps clear of where the picture has the room, besides what stays bright under the
    /// pointer. A block that finds no such place may cover them: they are dimmed while it is shown.
    pub obstacles: Vec<hints::Rect>,
    /// The font of the text of the hints, when it is not the one of every diagram.
    pub font: Option<f64>,
    /// Room the mark keeps from the label of its relation.
    pub label_room: f64,
    /// The place of the mark of a relation, by the index of the relation, where the builder has chosen it.
    pub signs: Vec<(usize, [f64; 2])>,
    /// The far corner of what the builder draws besides its nodes, frames, trunks and relations — the bands of a
    /// Gantt chart: the canvas and the legend lie beyond it.
    pub reach: [f64; 2],
}

/// The picture from its elements in their places: the canvas around them, the legend under them, the hints of
/// the relations where they find room, and the integrity check. `notes` are printed with those of the hints.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_geometry(
    spec: &DiagramSpec,
    spec_hash: &str,
    mut nodes: Vec<NodeGeometry>,
    frames: Vec<FrameGeometry>,
    mut edges: Vec<EdgeGeometry>,
    trunks: Vec<TrunkGeometry>,
    settings: &RenderSettings,
    mut notes: Vec<String>,
    hints: &HintScene,
) -> Result<GeometryFile, String> {
    align_tables(spec, &mut nodes);
    // Content bounds: nodes, frames, routes, labels.
    let (mut right, mut bottom) = (0f64, 0f64);
    let mut extend = |x: f64, y: f64| {
        right = right.max(x);
        bottom = bottom.max(y);
    };
    for node in &nodes {
        extend(node.x + node.width, node.y + node.height);
    }
    for frame in &frames {
        extend(frame.x + frame.width, frame.y + frame.height);
    }
    for trunk in &trunks {
        extend(trunk.to[0], trunk.to[1]);
    }
    extend(hints.reach[0], hints.reach[1]);
    for edge in &edges {
        for point in &edge.points {
            extend(point[0], point[1]);
        }
        if let Some(label) = &edge.label {
            extend(
                label.text_box.x + label.text_box.width,
                label.text_box.y + label.text_box.height,
            );
        }
    }
    let width = round(right + settings.canvas_margin_pixels);
    // Types in use: of nodes and of typed containers.
    let geometry_types: Vec<String> = nodes
        .iter()
        .map(|node| node.node_type.clone())
        .chain(frames.iter().filter_map(|frame| frame.frame_type.clone()))
        .collect();
    let (legend, legend_bottom) =
        build_legend(&geometry_types, bottom + settings.legend_gap_pixels, width, settings);
    let height = round(legend_bottom.unwrap_or(bottom) + settings.canvas_margin_pixels);
    // Hints take their places last: everything they must keep clear of has its place, and the picture its size.
    // The mark of a hint keeps away from the lines of the other relations and from the marks already placed.
    let mut others: Vec<Vec<[f64; 2]>> = edges.iter().map(|edge| edge.points.clone()).chain(hints.lines.iter().cloned()).collect();
    for (index, edge) in edges.iter_mut().enumerate() {
        if let Some(hint) = &spec.relations[index].hint {
            let own = std::mem::take(&mut others[index]);
            let (placed, sign_has_room) = place_hint(hint, edge, &nodes, &frames, &others, [width, height], hints, index)?;
            others[index] = own;
            if placed.leader.len() < 2 {
                notes.push(format!("hint of relation {}: no free way for its leader, the block stands without one", edge.id));
            }
            if placed.level == hints::LEVEL_OVERLAP {
                notes.push(format!(
                    "hint of relation {}: no free place on the picture, the block covers what it should keep clear of",
                    edge.id
                ));
            }
            if !sign_has_room {
                notes.push(format!(
                    "hint of relation {}: its line has no point clear of bends, crossings and ends, the mark stands where it has most room",
                    edge.id
                ));
            }
            others.extend(placed.leader.first().map(|&sign| vec![sign, sign]));
            edge.hint = Some(placed);
        }
    }
    for note in notes {
        eprintln!("  note: {note}");
    }
    let geometry = GeometryFile {
        format_version: GEOMETRY_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: spec_hash.to_string(),
        source_version: None,
        spec_text: None,
        layout_text: None,
        title: spec.title.clone(),
        view_box: [width, height],
        nodes,
        frames,
        edges,
        legend,
        node_types: settings
            .node_types
            .iter()
            .filter(|(kind, _)| nodes_have_type(&geometry_types, kind))
            .map(|(kind, style)| (kind.clone(), style.clone()))
            .collect(),
        style: spec.style.clone(),
        trunks,
        activations: Vec::new(),
        gantt: None,
    };
    check_geometry(&geometry)?;
    Ok(geometry)
}

/// Room a hint block keeps from what it must not cover and from the edge of the picture; the farthest distance
/// from the label that still counts as beside it; the step of the scan for a free place. Pixels.
const HINT_CLEARANCE: f64 = 6.0;
const HINT_NEAR: f64 = 48.0;
const HINT_SCAN_STEP: f64 = 12.0;
/// The leader of a hint. Step between the points of a rule it may arrive at, and how far from the ends of the
/// rule they keep. No piece of it is shorter than the least — a shorter one reads as a crooked line; the first
/// piece starts at the core in the middle of the mark and loses up to five pixels under the mark, so ten are
/// left in the open — and the whole is not longer than the most. What it adds to the cost of a place, in the pixels of the distance to
/// the label: a share of its length, a break counted as so many pixels.
const HINT_LEADER_STEP: f64 = 6.0;
const HINT_LEADER_RULE_END: f64 = 6.0;
const HINT_LEADER_LEAST: f64 = 15.0;
const HINT_LEADER_MOST: f64 = 170.0;
const HINT_LEADER_WEIGHT: f64 = 0.5;
const HINT_LEADER_TURN: f64 = 16.0;
/// When the nearest place of the mark gives its block no leader, the mark moves along the line: so many other
/// places are tried, each so far from the ones tried before.
const HINT_SIGN_TRIES: usize = 5;
const HINT_SIGN_APART: f64 = 20.0;
/// The mark of a hint on the line of its relation. Room it keeps from the ends of the line, where the arrowhead
/// and the borders of the nodes are; from the start of a rounded corner; from the line or the mark of another
/// relation — a crossing, a shared trunk; from its own label. The reach of a rounded corner along the line, as
/// the renderer draws it. Step between the points tried.
const HINT_SIGN_END: f64 = 18.0;
const HINT_SIGN_BEND: f64 = 14.0;
const HINT_SIGN_OTHER: f64 = 12.0;
pub(crate) const HINT_SIGN_LABEL: f64 = 4.0;
const HINT_SIGN_CORNER: f64 = 12.8;
const HINT_SIGN_STEP: f64 = 2.0;

/// Hint block of a relation and its place. The block keeps clear of what stays bright while the pointer is on
/// the relation: its line, its label, both its nodes and the titles of the frames that hold them. It wants to be
/// beside the label, or beside the middle of the line of a relation without a label. The mark of the hint stands
/// on the line by the centre of the label, and the leader goes from it to a rule of the block — a shelf along its
/// top, reached from above, or a bar along its left, reached from the left, whichever gives the better leader.
/// A place the leader does not reach is taken only when no place, no shape and no other point of the line for
/// the mark gives one. `others` are the lines of the other relations and the marks already placed. Returns the
/// hint and whether its mark found a point with room. `scene` adds what the builder of the picture knows; `index`
/// is the relation's.
#[allow(clippy::too_many_arguments)]
fn place_hint(
    hint: &str,
    edge: &EdgeGeometry,
    nodes: &[NodeGeometry],
    frames: &[FrameGeometry],
    others: &[Vec<[f64; 2]>],
    canvas: [f64; 2],
    scene: &HintScene,
    index: usize,
) -> Result<(HintGeometry, bool), String> {
    let paragraphs = hints::parse(hint).map_err(|error| format!("relation {}: {error}", edge.id))?;
    let ends: Vec<hints::Rect> = nodes
        .iter()
        .filter(|node| node.id == edge.from || node.id == edge.to)
        .map(|node| [node.x, node.y, node.x + node.width, node.y + node.height])
        .collect();
    let mut titles: Vec<hints::Rect> = Vec::new();
    for frame in frames {
        let holds = |end: &hints::Rect| {
            frame.x <= end[0] && frame.y <= end[1] && end[2] <= frame.x + frame.width && end[3] <= frame.y + frame.height
        };
        if ends.iter().any(holds) {
            let title = &frame.title;
            titles.push([title.x, title.y, title.x + title.width, title.y + title.height]);
        }
    }
    let mut forbidden: Vec<hints::Rect> = ends.iter().chain(&titles).copied().collect();
    for pair in edge.points.windows(2) {
        forbidden.push([
            pair[0][0].min(pair[1][0]),
            pair[0][1].min(pair[1][1]),
            pair[0][0].max(pair[1][0]),
            pair[0][1].max(pair[1][1]),
        ]);
    }
    let label = edge.label.as_ref().map(|label| {
        let b = &label.text_box;
        [b.x, b.y, b.x + b.width, b.y + b.height]
    });
    forbidden.extend(label);
    let anchor = label.unwrap_or_else(|| {
        let [x, y] = hints::middle(&edge.points);
        [x, y, x, y]
    });
    let clear = HINT_CLEARANCE;
    let forbidden: Vec<hints::Rect> = forbidden
        .into_iter()
        .map(|[x0, y0, x1, y1]| [x0 - clear, y0 - clear, x1 + clear, y1 + clear])
        .collect();
    // The mark first: on the line, by the centre of the label. The block hangs by it and the leader goes from it.
    let beside = [(anchor[0] + anchor[2]) / 2.0, (anchor[1] + anchor[3]) / 2.0];
    let room = scene.label_room;
    let avoid: Vec<hints::Rect> = label.iter().map(|&[x0, y0, x1, y1]| [x0 - room, y0 - room, x1 + room, y1 + room]).collect();
    let chosen = scene.signs.iter().find(|(edge, _)| *edge == index).map(|&(_, sign)| (vec![sign], true));
    let (signs, sign_has_room) = chosen.unwrap_or_else(|| hints::sign_places(&edge.points, beside, &hints::SignRoom {
        others,
        avoid: &avoid,
        end: HINT_SIGN_END,
        bend: HINT_SIGN_BEND,
        other: HINT_SIGN_OTHER,
        corner: HINT_SIGN_CORNER,
        step: HINT_SIGN_STEP,
    }));
    // The places of the mark to try: the nearest to the label, then a few others spread along the line.
    let mut tries: Vec<[f64; 2]> = Vec::new();
    for sign in signs {
        if tries.len() < HINT_SIGN_TRIES && tries.iter().all(|tried| (tried[0] - sign[0]).hypot(tried[1] - sign[1]) >= HINT_SIGN_APART) {
            tries.push(sign);
        }
    }
    // The leader keeps clear of the label, of the nodes and of the titles of their frames, with a little room.
    let blocked: Vec<hints::Rect> = ends.iter().chain(&label).chain(&titles).map(|&[x0, y0, x1, y1]| [x0 - 2.0, y0 - 2.0, x1 + 2.0, y1 + 2.0]).collect();
    // The leader from a mark to a block at a place: to a point of its shelf, from above, or of its bar, from the
    // left. Among the points are the one straight under the mark or level with it — a leader without a break —
    // and the ones a slant alone reaches.
    let leader_to = |sign: [f64; 2], rect: hints::Rect| {
        let inset = text::HINT_INSET;
        let [left, top, right, bottom] = [rect[0] + inset, rect[1] + inset, rect[2] - inset, rect[3] - inset];
        let along = |low: f64, high: f64, at: f64, off: f64| {
            let (low, high) = (low + HINT_LEADER_RULE_END, high - HINT_LEADER_RULE_END);
            let count = ((high - low) / HINT_LEADER_STEP).round().max(1.0) as usize;
            (0..=count)
                .map(move |index| low + (high - low) * index as f64 / count as f64)
                .chain([at, at - off, at + off])
                .filter(move |&value| value >= low && value <= high)
        };
        let mut targets: Vec<([f64; 2], HintRule)> = Vec::new();
        if top - sign[1] >= HINT_LEADER_LEAST / 2.0 && top - sign[1] <= HINT_LEADER_MOST {
            targets.extend(along(left, right, sign[0], top - sign[1]).map(|x| ([x, top], HintRule::Top)));
        }
        if left - sign[0] >= HINT_LEADER_LEAST / 2.0 && left - sign[0] <= HINT_LEADER_MOST {
            targets.extend(along(top, bottom, sign[1], left - sign[0]).map(|y| ([left, y], HintRule::Left)));
        }
        hints::leader(sign, &targets, &hints::LeaderRoom {
            core: [left + 1.0, top + 1.0, right - 1.0, bottom - 1.0],
            blocked: &blocked,
            line: &edge.points,
            least: HINT_LEADER_LEAST,
            most: HINT_LEADER_MOST,
            turn: HINT_LEADER_TURN,
        })
    };
    let blocks: Vec<_> = text::HINT_WIDTHS.iter().map(|&width| hints::wrap(&paragraphs, width)).collect();
    let sizes: Vec<[f64; 2]> = blocks.iter().map(|lines| text::hint_size(lines, scene.font.unwrap_or(text::HINT_FONT))).collect();
    let unled = hints::Scene {
        bounds: [clear, clear, canvas[0] - clear, canvas[1] - clear],
        forbidden: &forbidden,
        anchor,
        gap: clear,
        sign: tries[0],
        lead: HINT_LEADER_LEAST - text::HINT_INSET,
        way: &|_| None,
        near: HINT_NEAR,
        step: HINT_SCAN_STEP,
    };
    // A place with a leader, from the nearest mark that gives one; then a free place without; then any place.
    let led_clear_of = |forbidden: &[hints::Rect]| {
        tries.iter().find_map(|&sign| {
            let way = |rect: hints::Rect| leader_to(sign, rect).map(|(cost, ..)| HINT_LEADER_WEIGHT * cost);
            hints::place(&sizes, &hints::Scene { sign, way: &way, forbidden, ..unled }, true).map(|placed| (sign, placed))
        })
    };
    // First clear of the obstacles of the picture too, where it names any.
    let every: Vec<hints::Rect> =
        forbidden.iter().copied().chain(scene.obstacles.iter().map(|&[x0, y0, x1, y1]| [x0 - clear, y0 - clear, x1 + clear, y1 + clear])).collect();
    let led = Some(&every).filter(|_| !scene.obstacles.is_empty()).and_then(|every| led_clear_of(every)).or_else(|| led_clear_of(&forbidden));
    let (sign, (index, rect, level)) = led.unwrap_or_else(|| {
        let placed = hints::place(&sizes, &unled, false).unwrap_or_else(|| {
            let (index, rect) = hints::least_covered(&sizes, &unled);
            (index, rect, hints::LEVEL_OVERLAP)
        });
        (tries[0], placed)
    });
    let rect = rect.map(round);
    let sign = sign.map(round);
    let (leader, rule) = leader_to(sign, rect).map_or((vec![sign], HintRule::default()), |(_, way, rule)| (way, rule));
    Ok((HintGeometry {
        x: rect[0],
        y: rect[1],
        width: rect[2] - rect[0],
        height: rect[3] - rect[1],
        level,
        lines: blocks.into_iter().nth(index).unwrap_or_default(),
        leader: leader.into_iter().map(|point| point.map(round)).collect(),
        rule,
    }, sign_has_room))
}

/// Fallback line for an unrouted relation: from the middle of the source side facing the target to the middle
/// of the facing target side, with one jog halfway. The search penalises unrouted relations; the fallback
/// line only makes sure the diagram still renders.
fn fallback_route(source: &crate::grid::NodeBox, target: &crate::grid::NodeBox) -> Vec<(f64, f64)> {
    let center =
        |node: &crate::grid::NodeBox| ((node.x0 + node.x1) / 2.0, (node.y0 + node.y1) / 2.0);
    let ((source_x, source_y), (target_x, target_y)) = (center(source), center(target));
    if (target_x - source_x).abs() >= (target_y - source_y).abs() {
        let (start_x, end_x) = if target_x >= source_x {
            (source.x1, target.x0)
        } else {
            (source.x0, target.x1)
        };
        let middle = (start_x + end_x) / 2.0;
        vec![
            (start_x, source_y),
            (middle, source_y),
            (middle, target_y),
            (end_x, target_y),
        ]
    } else {
        let (start_y, end_y) = if target_y >= source_y {
            (source.y1, target.y0)
        } else {
            (source.y0, target.y1)
        };
        let middle = (start_y + end_y) / 2.0;
        vec![
            (source_x, start_y),
            (source_x, middle),
            (target_x, middle),
            (target_x, end_y),
        ]
    }
}

fn nodes_have_type(types: &[String], kind: &str) -> bool {
    types.iter().any(|node_type| node_type == kind)
}

/// Legend of the types in use: a title and items in rows left to right across the canvas width.
fn build_legend(
    used_types: &[String],
    top: f64,
    width: f64,
    settings: &RenderSettings,
) -> (Option<LegendGeometry>, Option<f64>) {
    let mut types: Vec<&str> = settings
        .node_types
        .keys()
        .map(String::as_str)
        .filter(|kind| nodes_have_type(used_types, kind))
        .collect();
    types.sort_by_key(|kind| (settings.node_types[*kind].order, kind.to_string()));
    if types.is_empty() {
        return (None, None);
    }
    let left = settings.canvas_margin_pixels;
    let title_y = round(top + text::LEGEND_TITLE_FONT);
    let mut items = Vec::new();
    let mut x = left;
    let mut baseline = title_y + text::LEGEND_TITLE_GAP;
    for kind in types {
        let label = settings.node_types[kind].legend.clone();
        let item_width = text::legend_item_width(&label);
        if x > left && x + item_width > width - settings.canvas_margin_pixels {
            x = left;
            baseline += text::LEGEND_LINE_GAP;
        }
        items.push(LegendItemGeometry {
            node_type: kind.to_string(),
            label,
            x: round(x),
            baseline: round(baseline),
        });
        x += item_width + text::LEGEND_ITEM_GAP;
    }
    (
        Some(LegendGeometry {
            title: settings.legend_title.clone(),
            x: left,
            title_y,
            items,
        }),
        Some(baseline + 4.0),
    )
}

/// Integrity check: numbers are finite, names unique, relation ends exist, every relation has a segment.
fn check_geometry(geometry: &GeometryFile) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut ids = std::collections::HashSet::new();
    for node in &geometry.nodes {
        if !ids.insert(node.id.as_str()) {
            problems.push(format!("node {}: duplicate name", node.id));
        }
        if ![node.x, node.y, node.width, node.height]
            .iter()
            .all(|value| value.is_finite())
        {
            problems.push(format!("node {}: not a number", node.id));
        }
    }
    for edge in &geometry.edges {
        if !ids.contains(edge.from.as_str()) || !ids.contains(edge.to.as_str()) {
            problems.push(format!("relation {}: no node", edge.id));
        }
        if edge.points.iter().flatten().any(|value| !value.is_finite()) {
            problems.push(format!("relation {}: not a number", edge.id));
        }
    }
    if !geometry.view_box.iter().all(|value| value.is_finite()) {
        problems.push("canvas: not a number".to_string());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "geometry of diagram \"{}\" is invalid: {}",
            geometry.title,
            problems.join("; ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_of_the_nodes_get_the_columns_of_the_diagram() {
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "nodes": [
                {"id": "port", "name": "Port", "table": [["<b>id</b>", "uuid", "PK"]]},
                {"id": "plain", "name": "Plain"},
                {"id": "ship", "name": "Ship", "table": [["hold_tonnes", "integer"], ["id", "uuid", "PK"]]}
            ]
        }))
        .unwrap();
        let mut nodes: Vec<NodeGeometry> = spec
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| node_geometry(node, 40.0 + 300.0 * index as f64, 20.0, 240.0, 72.0, 72.0, text::NAME_ON_ONE_LINE))
            .collect();
        let own: Vec<f64> = nodes[0].table.as_ref().unwrap().columns.clone();
        align_tables(&spec, &mut nodes);
        let columns = |index: usize| nodes[index].table.as_ref().unwrap().columns.clone();
        let offsets = |index: usize| columns(index).iter().map(|x| round(x - nodes[index].x)).collect::<Vec<_>>();
        // The same offsets in both nodes; the middle column moved to make room for the longer name of the other.
        assert_eq!(offsets(0), offsets(2));
        assert_ne!(columns(0), own);
        assert_eq!(offsets(0)[0], text::NODE_TABLE_PADDING);
        assert!(nodes[1].table.is_none());
        // The cells keep their source text with the tags.
        assert_eq!(nodes[0].table.as_ref().unwrap().rows[0][0], "<b>id</b>");
    }
    use crate::settings::Settings;

    #[test]
    fn legend_lists_types_of_nodes_and_containers_in_order() {
        let settings = Settings::for_tests();
        // `cloud` comes from a typed container only.
        let used = vec!["database".to_string(), "cloud".to_string(), "backend".to_string()];
        let (legend, _) = build_legend(&used, 100.0, 800.0, &settings.render);
        let kinds: Vec<String> = legend.unwrap().items.into_iter().map(|item| item.node_type).collect();
        assert_eq!(kinds, ["backend", "database", "cloud"]);
    }
}
