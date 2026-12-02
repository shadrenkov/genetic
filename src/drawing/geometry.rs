//! Diagram geometry in pixels: compacted layout + spec → everything visible in the picture.
//! Node rectangles and their line fonts, frames and title positions, relation polylines port to port,
//! relation label plates, legend and canvas. The passes over the drawn lines and labels are the routing's — the lanes
//! of a multiport and the labels beside them (`multiport`), the label passes (`pixel_labels`) —, run in their order by
//! `pipeline::build_geometry` between the pieces (`pieces`) and the finish (`finish_geometry`). The renderer (svg.rs,
//! lines.rs) computes none of this.

use crate::drawing::compaction::CompactedLayout;
use crate::content::{CAP_HEIGHT, ChildSizes, ContentLayout, ContentSizes, TagSizes};
use crate::picture::{BandTitleGeometry, ChildGeometry, ChildText, ChildrenGeometry, EdgeGeometry, EdgeLabelGeometry, FrameGeometry, GEOMETRY_FORMAT_VERSION, GeometryFile, GridGeometry, GridLine, GridTint, LegendGeometry, LegendItemGeometry, LegendTagGeometry, NodeGeometry, NodeShape, PictureGeometry, PlateGeometry, TableGeometry, TagStyle, TagsGeometry, TextBoxGeometry, TrunkGeometry};
use crate::graph::DiagramGraph;
use crate::settings::{NodeTypeStyle, RenderSettings, TagSettings};
use std::collections::BTreeSet;
use crate::sizes::RailSizes;
use crate::spec::{DiagramSpec, SpecNode, SpecTag};
use crate::text::{self, NodeText};
use crate::hashing::HashMap;
use crate::pixels::{Area, Rect, area, round};

/// Every box of the geometry file — a corner and a size — has its rectangle.
macro_rules! boxed {
    ($($kind:ty),*) => {$(
        impl $kind {
            pub fn area(&self) -> Area {
                area(self.x, self.y, self.width, self.height)
            }
        }
    )*};
}
boxed!(NodeGeometry, TextBoxGeometry, crate::picture::BarGeometry);
#[cfg(test)]
boxed!(FrameGeometry);

/// Every head the lines draw, as the room of the labels sees it (`lines::head_shapes`): of each relation in turn, by its
/// look — `shapes`, the shape of each band.
pub fn drawn_heads(edges: &[EdgeGeometry], shapes: &[Option<crate::looks::BandShape>], types: &crate::looks::NodeTypes) -> Vec<(Vec<[f64; 2]>, f64)> {
    edges
        .iter()
        .enumerate()
        .flat_map(|(edge, line)| crate::drawing::lines::head_shapes(line, crate::drawing::lines::line_look(line, types).as_ref(), shapes.get(edge).and_then(Option::as_ref)))
        .collect()
}

/// The pieces of a picture before the passes over its lines and labels: the nodes, the frames, the grid, the relations
/// as the routing laid them with their label plates, and the notes of what could not be drawn.
pub struct Pieces {
    pub nodes: Vec<NodeGeometry>,
    pub frames: Vec<FrameGeometry>,
    pub grid: Option<GridGeometry>,
    pub edges: Vec<EdgeGeometry>,
    pub notes: Vec<String>,
}

/// The pieces of an architecture diagram in pixels from its compacted layout, before the passes over its lines and
/// labels (`pipeline::build_geometry` runs them).
pub fn pieces(
    spec: &DiagramSpec,
    graph: &DiagramGraph,
    layout: &CompactedLayout,
    sizes: &RailSizes,
    settings: &RenderSettings,
) -> Result<Pieces, String> {
    let pixels = |rails: f64| round(rails * sizes.rail_pixels);
    check_types(spec, settings)?;
    let nodes: Vec<NodeGeometry> = spec
        .nodes
        .iter()
        .zip(&layout.node_boxes)
        .zip(&sizes.node_content)
        .map(|((node, node_box), content)| {
            let (x, y) = (pixels(node_box.x0), pixels(node_box.y0));
            let width = pixels(node_box.x1) - x;
            // The texts and the picture of a plain node stand in its slot; of a node of content, in the slot of the
            // model at its top, whatever its span and however the slot has grown.
            let height = pixels(node_box.y1) - y;
            let slot_height = match content.plain() {
                true => height,
                false => sizes.base_slot_pixels,
            };
            node_geometry(node, &spec.tags, [x, y, width, height], [slot_height, sizes.base_slot_pixels], sizes.name_fit, content, &sizes.content)
        })
        .collect();

    check_outlines(&nodes, settings)?;
    let mut frames: Vec<FrameGeometry> = layout
        .frames
        .iter()
        .map(|frame| {
            let container = &graph.containers[frame.container];
            let (x, y) = (pixels(frame.x0), pixels(frame.y0));
            FrameGeometry {
                id: container.id.clone(),
                lineage: spec.containers.iter().find(|spec_container| spec_container.id == container.id).map(|spec_container| spec_container.lineage.clone()).unwrap_or_default(),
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
                hint: spec.containers[frame.container].hint.clone(),
                frame_type: spec.containers[frame.container].container_type.clone(),
                line: container.line,
                step_badge: container.area.is_some() && sizes.band_step_badge(&container.label),
                cell: container.area.is_some() && sizes.table.is_some(),
                band: container.area.is_some() && sizes.table.is_none(),
                divider: container
                    .area
                    .filter(|_| sizes.table.is_none())
                    .and_then(|area| band_divider(spec, area.row.map(|span| span.first), area.column.map(|span| span.first))),
                steps: Vec::new(),
                // The cells, lanes and phases of the grid take no shape.
                shape: spec.containers[frame.container].shape.clone().filter(|_| container.area.is_none()),
            }
        })
        .collect();
    frames.extend(empty_band_frames(spec, graph, layout, sizes, &pixels));
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));
    // The cells of a table go last: they have no titles, and the hover finds the title of a frame by its place
    // among the frames.
    frames.sort_by_key(|frame| frame.cell);
    let place: HashMap<&str, usize> = frames.iter().enumerate().map(|(place, frame)| (frame.id.as_str(), place)).collect();
    let grid = grid_geometry(spec, graph, layout, sizes, &|container| place[graph.containers[container].id.as_str()]);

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
            step_badge: label.lines.first().is_some_and(|line| text::step_number(line).is_some()),
            // A fan's shared label — the one label a fan's relation without a label of its own can carry, on the
            // trunk or not — stands for every relation of its fan.
            stands_for: graph.edges[edge]
                .fan
                .filter(|_| !graph.edges[edge].has_label())
                .map(|fan| graph.fans[fan].edges.iter().filter(|&&other| other != edge).map(|&other| graph.edges[other].id.clone()).collect())
                .unwrap_or_default(),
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
                stand_in_route(&layout.node_boxes, edge.source, edge.target)
            };
            Ok(EdgeGeometry {
                id: edge.id.clone(),
                lineage: spec.relations[index].lineage.clone(),
                from: graph.nodes[edge.source].id.clone(),
                to: graph.nodes[edge.target].id.clone(),
                variant: "default".to_string(),
                line: crate::looks::relation_line(spec, index, &settings.node_types),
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
                kind: crate::looks::relation_kind(spec, index, &settings.node_types),
                lane: 0.0,
                fan: spec.relations[index].fan.clone(),
                crossed: Default::default(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Pieces { nodes, frames, grid, edges, notes })
}

/// By relation: a line in the lanes the routing laid (`routing.lane_room`).
pub(crate) fn lane_lines(layout: &CompactedLayout) -> Vec<bool> {
    layout.lanes.iter().map(|both| both.iter().any(Option::is_some)).collect()
}

/// By relation, at its source and at its target: an end in the lanes the routing laid, which the finishing pass leaves
/// where it stands.
pub(crate) fn lane_ends(layout: &CompactedLayout) -> Vec<[bool; 2]> {
    layout.lanes.iter().map(|both| both.map(|place| place.is_some())).collect()
}

/// How far the body of every relation reaches from its middle, pixels: half its band, or half the width of a line of
/// its type.
pub(crate) fn lane_bodies(spec: &DiagramSpec, graph: &DiagramGraph, settings: &RenderSettings, rail_pixels: f64) -> Vec<f64> {
    (0..spec.relations.len())
        .map(|edge| match graph.band(edge) {
            Some(band) => band.half * rail_pixels,
            None => crate::looks::relation_look(spec, edge, &settings.node_types).map_or(crate::looks::RELATION_WIDTH, |look| look.width) / 2.0,
        })
        .collect()
}

/// How far every relation reaches from its middle at its source and at its target, pixels, as the multiport spaces
/// its lanes: half the width of a line of its type; a band its outline, and at its target its head.
pub(crate) fn multiport_reach(spec: &DiagramSpec, graph: &DiagramGraph, settings: &RenderSettings, rail_pixels: f64) -> Vec<[f64; 2]> {
    (0..spec.relations.len())
        .map(|index| match graph.band(index) {
            Some(band) => [band.half, band.head_half].map(|rails| rails * rail_pixels),
            None => crate::looks::relation_look(spec, index, &settings.node_types)
                .map_or_else(crate::looks::plain_half_reach, |look| look.half_reach()),
        })
        .collect()
}

/// What the finishing pass moves lines among: the node boxes, the slots they span, the frames and the ports of the
/// sides of the nodes, in pixels; `reach` — how wide every relation is at its ends, as `multiport_reach` gives it.
pub(crate) fn finish_scene(
    layout: &CompactedLayout,
    nodes: &[NodeGeometry],
    frames: &[FrameGeometry],
    sizes: &RailSizes,
    reach: Vec<[f64; 2]>,
) -> crate::drawing::finish::Scene {
    let pixels = |rails: f64| round(rails * sizes.rail_pixels);
    let spans = layout
        .node_spans
        .iter()
        .map(|span| Rect { x0: pixels(span.x0), y0: pixels(span.y0), x1: pixels(span.x1), y1: pixels(span.y1) })
        .collect();
    let ports = layout
        .side_ports
        .iter()
        .map(|sides| sides.map(|ports| ports.map(|ports| crate::drawing::compaction::SidePorts { middle: pixels(ports.middle), spacing: pixels(ports.spacing), reach: pixels(ports.reach) })))
        .collect();
    crate::drawing::finish::Scene::of(nodes, spans, frames, ports, reach)
}

/// A side of a band stands on a side of the table when they differ by less than this, pixels: both are rounded.
const TABLE_CORNER_TOLERANCE: f64 = 0.01;

/// The table of a grid drawn as a table, from the cells and the empty bands of the layout: the outer rectangle
/// around the strips and the cells; a separator on every border between two rows or two columns, across the whole
/// table but for the areas it would cross; the borders of the strips towards the cells; a title cell per row in the
/// left strip, as high as its row, and per column in the top strip, as wide as its column, laid out as the head of a
/// node; the pale fill of every typed row and column; the title of every area of the map. `frame_of` — the place of the frame of a cell container
/// among the frames of the picture. None for a grid drawn as frames and without a grid.
pub(crate) fn grid_geometry(
    spec: &DiagramSpec,
    graph: &DiagramGraph,
    layout: &CompactedLayout,
    sizes: &RailSizes,
    frame_of: &dyn Fn(usize) -> usize,
) -> Option<GridGeometry> {
    let (author, table) = (spec.grid.as_ref()?, sizes.table.as_ref()?);
    let pixels = |rails: f64| round(rails * sizes.rail_pixels);
    let cells = crate::slots::grid_outline(graph, &layout.frames, &layout.bands)?;
    let outer = crate::slots::table_outline(cells, sizes);
    let [left, top, right, bottom] = [outer.x0, outer.y0, outer.x1, outer.y1].map(pixels);
    let [cells_left, cells_top] = [cells.x0, cells.y0].map(pixels);
    // By dimension, the rows and then the columns: the low and the high side of every band, from the frames of the
    // areas that start and that end in it and from the empty bands, and the frames of the areas over it. A grid
    // without rows or without columns counts the bands of its map.
    let map = crate::grid::map_areas(author);
    let count = |dimension: usize, own: usize| {
        map.iter().filter_map(|(_, area)| [area.row, area.column][dimension]).map(|span| span.last + 1).fold(own, usize::max)
    };
    let counts = [count(0, author.rows.len()), count(1, author.columns.len())];
    let mut sides: [Vec<[Option<f64>; 2]>; 2] = counts.map(|count| vec![[None; 2]; count]);
    let mut members: [Vec<Vec<usize>>; 2] = counts.map(|count| vec![Vec::new(); count]);
    for (container, frame) in layout.frames.iter().enumerate() {
        let Some(area) = graph.containers[container].area else { continue };
        for (dimension, band, [low, high]) in [(0, area.row, [frame.y0, frame.y1]), (1, area.column, [frame.x0, frame.x1])] {
            if let Some(band) = band {
                sides[dimension][band.first][0] = Some(pixels(low));
                sides[dimension][band.last][1] = Some(pixels(high));
                for place in band.first..=band.last {
                    members[dimension][place].push(frame_of(container));
                }
            }
        }
    }
    for band in &layout.bands {
        let empty = &graph.grid_empty_bands[band.empty];
        let (dimension, span) = match empty.axis {
            crate::slots::Axis::Down => (0, [band.frame.y0, band.frame.y1]),
            crate::slots::Axis::Right => (1, [band.frame.x0, band.frame.x1]),
        };
        sides[dimension][empty.band] = span.map(|side| Some(pixels(side)));
    }
    // A line between two bands lies on the high side of the band before it, else on the low side of the band after
    // it. A free line, which no area ends or starts at, splits its run of bands by the title needs of the bands,
    // else evenly.
    let spans: [Vec<Option<[f64; 2]>>; 2] = std::array::from_fn(|dimension| {
        let bands = &sides[dimension];
        let needs = if dimension == 0 { &table.row_needs } else { &table.column_needs };
        let weight = |band: usize| needs.get(band).copied().unwrap_or(1.0);
        let mut lines: Vec<Option<f64>> = (0..=bands.len())
            .map(|line| line.checked_sub(1).and_then(|before| bands[before][1]).or(bands.get(line).and_then(|band| band[0])))
            .collect();
        for line in 1..bands.len() {
            let (Some(from), None) = (lines[line - 1], lines[line]) else { continue };
            let Some(next) = (line + 1..=bands.len()).find(|&next| lines[next].is_some()) else { continue };
            let share = weight(line - 1) / (line - 1..next).map(weight).sum::<f64>();
            lines[line] = lines[next].map(|to| round(from + (to - from) * share));
        }
        bands.iter().enumerate().map(|(band, [low, high])| low.or(lines[band]).zip(high.or(lines[band + 1])).map(|(low, high)| [low, high])).collect()
    });
    // The areas of the map: their spans, their blocks by dimension and the line their item sets.
    let blocks: Vec<(&str, [crate::grid::BandSpan; 2], [[f64; 2]; 2], Option<crate::spec::LineStyle>)> = map
        .iter()
        .filter_map(|(id, area)| {
            let bands = [area.row?, area.column?];
            let block = |dimension: usize| Some([spans[dimension][bands[dimension].first]?[0], spans[dimension][bands[dimension].last]?[1]]);
            Some((id.as_str(), bands, [block(0)?, block(1)?], crate::grid::area_item(author, id).line))
        })
        .collect();
    // A line between two bands takes the line of an area on either side that sets one, of two the earlier; else the
    // line of a band on either side that sets one, of two the earlier; else the border of the grid. It runs in
    // pieces across the table, none across an area. The border of a strip is the low line of the first band, solid
    // unless that band sets one.
    let line_of = |dimension: usize, place: usize| [&author.rows, &author.columns][dimension].get(place).and_then(|band| band.line);
    let mut separators = Vec::new();
    let mut rules = Vec::new();
    for (dimension, bands) in spans.iter().enumerate() {
        let placed: Vec<(usize, [f64; 2])> = bands.iter().enumerate().filter_map(|(place, span)| span.map(|span| (place, span))).collect();
        let points = |at: f64, [from, to]: [f64; 2]| match dimension {
            0 => [[from, at], [to, at]],
            _ => [[at, from], [at, to]],
        };
        let (across, other) = if dimension == 0 { ([left, right], 1) } else { ([top, bottom], 0) };
        for pair in placed.windows(2) {
            let (line, at) = (pair[1].0, pair[0].1[1]);
            let band = line_of(dimension, pair[0].0).or(line_of(dimension, pair[1].0)).unwrap_or(author.border);
            let crossing = |spans: &[crate::grid::BandSpan; 2]| spans[dimension].first < line && line <= spans[dimension].last;
            let ending = |spans: &[crate::grid::BandSpan; 2]| spans[dimension].last + 1 == line;
            let beside = blocks.iter().filter(|block| ending(&block.1)).chain(blocks.iter().filter(|block| block.1[dimension].first == line));
            let mut cuts: Vec<f64> = blocks.iter().flat_map(|block| block.2[other]).chain(across).collect();
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
            let mut pieces: Vec<([f64; 2], crate::spec::LineStyle)> = Vec::new();
            for piece in cuts.windows(2).filter(|piece| across[0] <= piece[0] && piece[1] <= across[1]) {
                let middle = (piece[0] + piece[1]) / 2.0;
                let over = |block: &[[f64; 2]; 2]| block[other][0] < middle && middle < block[other][1];
                if blocks.iter().any(|block| crossing(&block.1) && over(&block.2)) {
                    continue;
                }
                let style = beside.clone().filter(|block| over(&block.2)).find_map(|block| block.3).unwrap_or(band);
                match pieces.last_mut() {
                    Some((span, last)) if span[1] == piece[0] && *last == style => span[1] = piece[1],
                    _ => pieces.push(([piece[0], piece[1]], style)),
                }
            }
            separators.extend(pieces.into_iter().map(|(span, line)| GridLine { points: points(at, span), line }));
        }
        let (strip_side, outer_side) = if dimension == 0 { (cells_top, top) } else { (cells_left, left) };
        if strip_side > outer_side {
            let line = placed.first().and_then(|&(first, _)| line_of(dimension, first)).unwrap_or_default();
            rules.push(GridLine { points: points(strip_side, across), line });
        }
    }
    // The rules of the strip of the row titles first, as the separators of the rows come first.
    rules.reverse();
    // The title cell of a band or an area, `[x, y, width, height]` its rectangle: laid out as the head of a node. The
    // head of a row and of a column stands in the middle of its cell's height, of a column also in the middle of the
    // column's width; the cell of an area is as large as its title, so its head stands in the corner.
    let title_cell = |title: &crate::sizes::BandTitle, band: &crate::spec::SpecBand, row: bool, [x, y, width, height]: [f64; 4], cells: &[usize]| {
        let lines = table.lines(title, width);
        let description_lines = table.description_lines(title, width);
        // The head of a node: the picture on the left, the title and the description beside it from its top.
        let title_height = table.text_height(lines.len());
        let text_height = title_height + table.description_height(description_lines.len());
        let picture_height = if title.pictured { table.picture } else { 0.0 };
        let text_width = lines
            .iter()
            .enumerate()
            .map(|(index, line)| text::text_width(line, table.font) + if index == 0 { table.indent(title) } else { 0.0 })
            .chain(description_lines.iter().map(|line| text::text_width(line, table.description_font)))
            .fold(0.0, f64::max)
            .min(table.text_width(title, width));
        // A title over its description stands in the middle of the width of its cell, its lines centred; a row's
        // title alone starts at the left. Every title stands in the middle of its cell's height, so the titles of
        // one strip line up whatever the tallest of them. A title with a picture is the head of a node: the
        // picture on the left, the text beside it from the left, each in the middle of the cell's height; the
        // head starts at the left of a row's cell and stands as one block in the middle of a column's width.
        let described = !description_lines.is_empty();
        let centred = x + table.padding.max((width - table.beside(title) - text_width) / 2.0);
        let middle = |extent: f64| y + table.padding.max((height - extent) / 2.0);
        let (head_left, head_top, text_top) = match (title.pictured, row) {
            (true, true) => (x + table.padding, middle(picture_height), middle(text_height)),
            (true, false) => (centred, middle(picture_height), middle(text_height)),
            (false, row) => {
                let top = middle(text_height);
                (if described || !row { centred } else { x + table.padding }, top, top)
            }
        };
        let text_left = head_left + table.beside(title);
        BandTitleGeometry {
            lineage: band.lineage.clone(),
            id: band.id.clone(),
            row,
            x,
            y,
            width: round(width),
            height: round(height),
            text: TextBoxGeometry {
                x: round(text_left),
                y: round(text_top),
                width: round(if row && !described { table.text_width(title, width) } else { text_width }),
                height: round(title_height),
                size: table.font,
            },
            step: title.step.clone(),
            lines,
            line_step: table.line_step,
            description: (!description_lines.is_empty()).then(|| TextBoxGeometry {
                x: round(text_left),
                y: round(text_top + title_height + table.line_step - table.font),
                width: round(if row && !described { table.text_width(title, width) } else { text_width }),
                height: round(table.description_height(description_lines.len()) - (table.line_step - table.font)),
                size: table.description_font,
            }),
            description_lines,
            description_step: table.description_step,
            picture: band.picture.clone().map(|name| PictureGeometry { name, x: round(head_left), y: round(head_top), size: table.picture }),
            band_type: band.band_type.clone(),
            href: band.href.clone(),
            hint: band.hint.clone(),
            cells: cells.to_vec(),
        }
    };
    // A typed band or area: a pale fill over its rectangle `[x, y, width, height]`, its corners on the table's
    // rounded as the table is.
    let tint = |[x, y, width, height]: [f64; 4], kind: &str, cells: &[usize], area: bool| {
        let on = |a: f64, b: f64| (a - b).abs() < TABLE_CORNER_TOLERANCE;
        let (at_left, at_top, at_right, at_bottom) = (on(x, left), on(y, top), on(x + width, right), on(y + height, bottom));
        GridTint {
            x: round(x),
            y: round(y),
            width: round(width),
            height: round(height),
            band_type: kind.to_string(),
            rounded: [at_left && at_top, at_right && at_top, at_right && at_bottom, at_left && at_bottom],
            cells: cells.to_vec(),
            area,
        }
    };
    let (mut titles, mut tints) = (Vec::new(), Vec::new());
    for (dimension, bands) in [(0, &author.rows), (1, &author.columns)] {
        for (place, band) in bands.iter().enumerate() {
            let Some([low, high]) = spans[dimension][place] else { continue };
            let row = dimension == 0;
            let title = if row { &table.rows[place] } else { &table.columns[place] };
            let rect = match row {
                true => [left, low, cells_left - left, high - low],
                false => [low, top, high - low, cells_top - top],
            };
            titles.push(title_cell(title, band, row, rect, &members[dimension][place]));
            if let Some(kind) = &band.band_type {
                let rect = match row {
                    true => [left, low, right - left, high - low],
                    false => [low, top, high - low, bottom - top],
                };
                tints.push(tint(rect, kind, &members[dimension][place], false));
            }
        }
    }
    // The title of an area: in the top-left corner of its block, where a lane has its title, on the frame of the area.
    // A typed area tints its block over the tints of its bands.
    let mut areas = Vec::new();
    for &(id, [row, column], [rows, columns], _) in &blocks {
        let area = crate::grid::GridArea { row: Some(row), column: Some(column) };
        let item = crate::grid::area_item(author, id);
        let cells: Vec<usize> = graph.containers.iter().position(|container| container.area == Some(area)).map(frame_of).into_iter().collect();
        let corner = [columns[0] + text::FRAME_TITLE_INSET, rows[0] + sizes.cell_room.title_inset];
        if let Some((title, [width, height])) = table.area(area) {
            areas.push(title_cell(title, &item, false, [corner[0], corner[1], width, height], &cells));
        }
        if let Some(kind) = &item.band_type {
            tints.push(tint([columns[0], rows[0], columns[1] - columns[0], rows[1] - rows[0]], kind, &cells, true));
        }
    }
    Some(GridGeometry {
        x: left,
        y: top,
        width: round(right - left),
        height: round(bottom - top),
        cells: [cells_left, cells_top],
        stroke: table.separator,
        separators,
        rules,
        titles,
        tints,
        areas,
    })
}

/// The rows and the columns of a grid drawn as frames that hold no node: each a frame of its title alone, with the
/// look of its band. A table draws them itself.
fn empty_band_frames(
    spec: &DiagramSpec,
    graph: &DiagramGraph,
    layout: &CompactedLayout,
    sizes: &RailSizes,
    pixels: &dyn Fn(f64) -> f64,
) -> Vec<FrameGeometry> {
    let Some(grid) = spec.grid.as_ref().filter(|grid| crate::grid::drawing(grid) == crate::grid::Drawing::Frames) else {
        return Vec::new();
    };
    layout
        .bands
        .iter()
        .map(|band| {
            let empty = &graph.grid_empty_bands[band.empty];
            let spec_band = match empty.axis {
                crate::slots::Axis::Down => &grid.rows[empty.band],
                crate::slots::Axis::Right => &grid.columns[empty.band],
            };
            let frame = &band.frame;
            let (x, y) = (pixels(frame.x0), pixels(frame.y0));
            FrameGeometry {
                id: spec_band.id.clone(),
                lineage: spec_band.lineage.clone(),
                label: empty.label.clone(),
                depth: 1,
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
                href: spec_band.href.clone(),
                hint: spec_band.hint.clone(),
                frame_type: spec_band.band_type.clone(),
                line: spec_band.line.unwrap_or(crate::spec::LineStyle::Solid),
                step_badge: sizes.band_step_badge(&empty.label),
                cell: false,
                band: true,
                divider: spec_band.line.is_none().then_some(grid.border),
                steps: Vec::new(),
                shape: None,
            }
        })
        .collect()
}

/// The line of the borders a band of the grid drawn as frames shares with its neighbours, when it sets no line of its
/// own: the `border` of the grid, dashed by default. None for a band with a line of its own.
fn band_divider(spec: &DiagramSpec, row: Option<usize>, column: Option<usize>) -> Option<crate::spec::LineStyle> {
    let grid = spec.grid.as_ref()?;
    let band = row.map(|row| &grid.rows[row]).or(column.map(|column| &grid.columns[column]))?;
    band.line.is_none().then_some(grid.border)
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
    for node in &spec.nodes {
        for (index, child) in node.children.iter().enumerate() {
            if let Some(child_type) = &child.node_type
                && !settings.node_types.contains_key(child_type)
            {
                return Err(format!(
                    "node {}: child {}: type \"{child_type}\" is not defined in node.types.toml; known types: {}",
                    node.id,
                    index + 1,
                    settings.node_types.keys().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    // A band first: a cell container takes the type of its band, and the band is what the author wrote.
    if let Some(grid) = &spec.grid {
        let bands = grid.rows.iter().map(|band| ("row", band)).chain(grid.columns.iter().map(|band| ("column", band)));
        for (dimension, band) in bands.chain(grid.areas.iter().map(|band| ("area", band))) {
            if let Some(band_type) = &band.band_type
                && !settings.node_types.contains_key(band_type)
            {
                return Err(format!(
                    "{dimension} {}: type \"{band_type}\" is not defined in node.types.toml; known types: {}",
                    band.id,
                    settings.node_types.keys().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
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

/// Every outline lies in the box it is drawn in: an outline of one's own that reaches out of it is an error naming the
/// type and the node, for it would cover what stands beside.
pub(crate) fn check_outlines(nodes: &[NodeGeometry], settings: &RenderSettings) -> Result<(), String> {
    for node in nodes {
        let Some(shaped) = &node.shape else { continue };
        let Some(outline) = &shaped.shape.outline else { continue };
        let [_, _, width, height] = shaped.outline;
        let out = outline.out_of_box(width, height, settings.outline_flatness_pixels);
        if out > crate::shapes::OUT_OF_BOX_TOLERANCE {
            return Err(format!("type \"{}\": shape: the outline of node {} reaches {} px out of its box", node.node_type, node.id, text::number(out)));
        }
    }
    Ok(())
}

/// The block of a node's content that stands under its texts: its table or its children.
const BLOCK_UNDER_TEXTS: usize = 1;
pub(crate) use crate::text::FIGURE_TEXT_GAP;

/// A node in its rectangle `[x, y, width, height]`: the lines of its text with their fonts, its picture, and the
/// blocks of its content where the content rule puts them — its table or its children, and its tags. `defined` —
/// the tags of the diagram; `slot_height` is the height of the part that holds the texts and the picture — the
/// whole node, or its first slot when its content makes it taller — and `picture_slot` the height of the slot of
/// the model, which sizes the picture and the room beside it, however the slot has grown. The picture stands
/// centred in the height of its part, or of the whole node when the tags stand beside it. `name_fit` — the rule the
/// common width was found by; `content` — the node's content laid out in that width; `sizes` — the sizes of
/// children and plates.
#[allow(clippy::too_many_arguments)]
pub(crate) fn node_geometry(
    node: &SpecNode,
    defined: &[SpecTag],
    [x, y, width, height]: [f64; 4],
    [slot_height, picture_slot]: [f64; 2],
    name_fit: text::NameFit,
    content: &ContentLayout,
    sizes: &ContentSizes,
) -> NodeGeometry {
    // A shape keeps its padding free: the content stands in the box less it, `cx` and `cw` across.
    let [top_pad, right_pad, bottom_pad, left_pad] = node.shape.as_ref().filter(|shape| !shape.text.is_figure()).map_or([0.0; 4], |shape| shape.padding);
    let (cx, cw) = (x + left_pad, width - left_pad - right_pad);
    let tops = content.tops_from(y);
    let table = (!node.table.is_empty()).then(|| {
        let table = crate::sizes::node_table_layout(node, cw, picture_slot, name_fit);
        TableGeometry {
            top_height: table.top_height,
            columns: table.columns.iter().map(|&column| round(cx + column)).collect(),
            // The first baseline: one pixel above the foot of the first row.
            y: round(tops[BLOCK_UNDER_TEXTS] + text::NODE_TABLE_FONT - 1.0),
            step: text::NODE_TABLE_LINE_STEP,
            size: text::NODE_TABLE_FONT,
            rows: table.rows,
        }
    });
    let children = (!node.children.is_empty()).then(|| children_geometry(node, [cx, cw], tops[BLOCK_UNDER_TEXTS], content.head_room(), &sizes.children));
    let insets = crate::content::tag_insets(node, picture_slot);
    let column = [cx + insets[0], crate::content::tag_room(cw, insets)];
    let beside = crate::content::tags_beside_picture(node);
    let tags = match beside {
        // Beside the picture the tags stand at the bottom of the column, the texts over them in the room left.
        true => {
            let room = content.head_room();
            let shown: Vec<&SpecTag> = crate::content::node_tags(node, defined).into_iter().map(|(_, tag)| tag).collect();
            let plates = sizes.tags.lines_height(sizes.tags.plate_lines(&shown, column[1]).len());
            Some(tags_geometry(node, defined, column, tops[0] + room - plates, room - plates - sizes.gap, &sizes.tags))
        }
        // Otherwise the tags are the last block: it stands on the bottom of the box.
        false => tops
            .last()
            .filter(|_| !crate::content::node_tags(node, defined).is_empty())
            .map(|&top| tags_geometry(node, defined, column, top, content.head_room(), &sizes.tags)),
    };
    let picture_room = if beside { height } else { slot_height };
    let picture = node.picture.as_ref().map(|name| PictureGeometry {
        name: name.clone(),
        x: cx + text::NODE_PICTURE_PAD,
        y: y + top_pad + (text::NODE_PICTURE_PAD + (picture_room - top_pad - bottom_pad - picture_slot) / 2.0),
        size: text::picture_side(picture_slot),
    });
    let lines = text::node_lines(
        &NodeText {
            name: &node.name,
            description: node.description.as_deref(),
            technology: node.technology.as_deref(),
            has_icon: node.logo.is_some(),
            has_picture: picture.is_some(),
        },
        match picture {
            Some(_) => text::width_beside_picture(cw, picture_slot),
            None => cw,
        },
        name_fit,
    );
    // A plain node in a grown slot keeps the look of a node of the model's slot, centred in its own; a shape keeps
    // its texts in the room its padding leaves.
    let room = (content.plain() && slot_height > picture_slot).then(|| [round(y + (slot_height - picture_slot) / 2.0), picture_slot]);
    let shape = node.shape.as_ref().map(|shape| NodeShape {
        shape: shape.clone(),
        outline: match shape.text.is_figure() {
            true => {
                let side = sizes.figure.min(width).min(height);
                [round(x + (width - side) / 2.0), round(y + (height - side) / 2.0), side, side]
            }
            false => [x, y, width, height],
        },
        content: [cx, y + top_pad, cw, height - top_pad - bottom_pad],
    });
    let under = table
        .as_ref()
        .map(|table| table.top_height)
        .or(children.as_ref().map(|children| children.top_height))
        .or(tags.as_ref().map(|tags| tags.top_height));
    // A figure shows its name alone, fitted into the room right of the figure and above its middle line.
    if let Some(NodeShape { outline: [fx, _, side, _], .. }) = shape.as_ref().filter(|shaped| shaped.shape.text.is_figure()) {
        let lines = text::figure_lines(&node.name, x + width - (fx + side));
        return NodeGeometry {
            id: node.id.clone(),
            node_type: node.node_type.clone(),
            lineage: node.lineage.clone(),
            x,
            y,
            width,
            height,
            name: lines.name,
            description: None,
            technology: None,
            icon: None,
            picture: None,
            href: node.href.clone(),
            hint: node.hint.clone(),
            line: node.line.unwrap_or_default(),
            corner: None,
            table: None,
            children: None,
            tags: None,
            text_room: None,
            volume: node.style.volume,
            shape,
        };
    }
    let text_room = match (&shape, room) {
        (None, room) => room,
        (Some(_), Some([top, height])) => Some([top + top_pad, height - top_pad - bottom_pad]),
        (Some(_), None) => Some(match under {
            Some(under) => [y + top_pad, under],
            None => [y + top_pad, height - top_pad - bottom_pad],
        }),
    };
    NodeGeometry {
        id: node.id.clone(),
        node_type: node.node_type.clone(),
        lineage: node.lineage.clone(),
        x,
        y,
        width,
        height,
        name: lines.name,
        description: lines.description,
        technology: lines.technology,
        icon: node.logo.clone(),
        picture,
        href: node.href.clone(),
        hint: node.hint.clone(),
        line: node.line.unwrap_or_default(),
        corner: node.corner.clone(),
        table,
        children,
        tags,
        text_room,
        volume: node.style.volume,
        shape,
    }
}

/// The plate of a tag with its top left corner at `[x, y]`: its picture in its square after the padding, centred in
/// the height of the plate, then its label centred by its capitals. `index` — the place of the tag among the tags of
/// the diagram.
pub(crate) fn plate_geometry(tag: &SpecTag, index: usize, [x, y]: [f64; 2], sizes: &TagSizes) -> PlateGeometry {
    let picture = tag.picture.as_ref().map(|name| PictureGeometry {
        name: name.clone(),
        x: round(x + sizes.padding),
        y: round(y + (sizes.plate_height - sizes.picture) / 2.0),
        size: sizes.picture,
    });
    let label_x = x + sizes.padding + if picture.is_some() { sizes.picture + sizes.picture_gap } else { 0.0 };
    PlateGeometry {
        tag: tag.id.clone(),
        index,
        x: round(x),
        y: round(y),
        width: round(sizes.plate_width(tag)),
        height: sizes.plate_height,
        label: tag.label.as_ref().map(|label| ChildText {
            text: label.clone(),
            size: sizes.font,
            y: round(y + (sizes.plate_height + sizes.font * CAP_HEIGHT) / 2.0),
        }),
        label_x: round(label_x),
        picture,
        corner: sizes.corner,
        hint: tag.hint.clone(),
    }
}

/// The tags of a node in their room `[left, width]` from the top of their block: the plates line under line from the
/// left of the room, in the places `TagSizes::plate_lines` gives them. `top_height` — the height of the node's texts
/// above.
fn tags_geometry(node: &SpecNode, defined: &[SpecTag], [left, room]: [f64; 2], top: f64, top_height: f64, sizes: &TagSizes) -> TagsGeometry {
    let tags = crate::content::node_tags(node, defined);
    let shown: Vec<&SpecTag> = tags.iter().map(|(_, tag)| *tag).collect();
    let plates = sizes
        .plate_lines(&shown, room)
        .iter()
        .enumerate()
        .flat_map(|(line, plates)| {
            let y = top + line as f64 * (sizes.plate_height + sizes.line_gap);
            plates.iter().map(move |&(place, offset, _)| (place, [left + offset, y]))
        })
        .map(|(place, corner)| plate_geometry(tags[place].1, tags[place].0, corner, sizes))
        .collect();
    TagsGeometry { top_height, plates }
}

/// The colours of the tags the nodes carry, in the order of the tags of the diagram: the author's colour in both
/// themes, or the palette entry of the tag's place in each; the label and the picture in whichever of the two text
/// colours of the model contrasts more with the fill.
pub(crate) fn tag_styles(spec: &DiagramSpec, nodes: &[NodeGeometry], settings: &TagSettings) -> Vec<TagStyle> {
    let carried: std::collections::BTreeSet<usize> =
        nodes.iter().flat_map(|node| node.tags.iter().flat_map(|tags| &tags.plates)).map(|plate| plate.index).collect();
    let entry = |palette: &[String], index: usize| palette[index % palette.len()].clone();
    carried
        .into_iter()
        .map(|index| {
            let fill = match &spec.tags[index].color {
                Some(color) => [color.clone(), color.clone()],
                None => [entry(&settings.palette_light, index), entry(&settings.palette_dark, index)],
            };
            let text = fill.clone().map(|fill| crate::drawing::styles::contrast_text(&fill, &settings.text_light, &settings.text_dark).to_string());
            TagStyle { index, fill, text }
        })
        .collect()
}

/// The children of a node `[x, width]` from the top of their block: the frames one under another across the node
/// between the side paddings of a table; in each the name and the description centred by their capitals in the
/// padding, the type mark at the left and the brand icon at the right on the line of the name. `top_height` — the
/// height of the node's texts above.
fn children_geometry(node: &SpecNode, [x, width]: [f64; 2], top: f64, top_height: f64, sizes: &ChildSizes) -> ChildrenGeometry {
    let (left, frame_width) = (x + text::NODE_TABLE_PADDING, width - 2.0 * text::NODE_TABLE_PADDING);
    let marked = sizes.mark + sizes.mark_gap;
    let items = node
        .children
        .iter()
        .zip(sizes.frames(&node.children))
        .map(|(child, (offset, height))| {
            let frame = top + offset;
            let name_y = frame + sizes.padding + sizes.name_font * (1.0 + CAP_HEIGHT) / 2.0;
            let text_x = left + sizes.inset + if child.node_type.is_some() { marked } else { 0.0 };
            let child_type = child.node_type.as_deref();
            ChildGeometry {
                lineage: child.lineage.clone(),
                y: round(frame),
                height: round(height),
                text_x: round(text_x),
                name: ChildText { text: child.name.clone(), size: sizes.name_font, y: round(name_y) },
                description: child.description.as_ref().map(|description| ChildText {
                    text: description.clone(),
                    size: sizes.description_font,
                    y: round(name_y + sizes.line_step),
                }),
                mark_y: round(name_y - sizes.name_font * CAP_HEIGHT / 2.0 - sizes.mark / 2.0),
                node_type: child.node_type.clone(),
                tone: format!("{}-{}", child_type.unwrap_or(NO_CHILD_TYPE), node.node_type),
                stroke: child_type.unwrap_or(&node.node_type).to_string(),
                icon: child.logo.clone(),
                href: child.href.clone(),
                hint: child.hint.clone(),
                corner: child.corner.clone(),
                line: child.line.filter(|line| *line != crate::spec::LineStyle::Solid),
            }
        })
        .collect();
    ChildrenGeometry {
        top_height,
        x: round(left),
        width: round(frame_width),
        mark_x: round(left + sizes.inset),
        icon_x: round(left + frame_width - sizes.inset - sizes.mark),
        mark: sizes.mark,
        corner: sizes.corner,
        items,
    }
}

/// The child part of the tone of a child without a type.
pub(crate) const NO_CHILD_TYPE: &str = "none";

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
    // The tables of one room share their columns: a shaped node's table stands in the room its padding leaves.
    let mut widths: Vec<f64> = Vec::new();
    for &(position, _) in &tabled {
        let width = nodes[position].content_box()[2];
        if !widths.contains(&width) {
            widths.push(width);
        }
    }
    for width in widths {
        let group: Vec<(usize, &SpecNode)> = tabled.iter().copied().filter(|&(position, _)| nodes[position].content_box()[2] == width).collect();
        let tables: Vec<&[Vec<String>]> = group.iter().map(|(_, node)| node.table.as_slice()).collect();
        for (&(position, node), columns) in group.iter().zip(text::tables_columns(&tables, width)) {
            let x = nodes[position].content_box()[0];
            if let Some(table) = &mut nodes[position].table {
                table.columns = columns.edges.iter().map(|&edge| round(x + edge)).collect();
                table.rows = text::table_rows(&node.table, &columns).0;
            }
        }
    }
}

/// The picture from its elements in their places: the canvas around them and around `reach` — the far corner of what
/// the builder draws besides its nodes, frames, trunks and relations, the bands of a Gantt chart —, the legend under
/// them, the texts of the hints on their relations, and the integrity check. `notes` are printed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_geometry(
    spec: &DiagramSpec,
    spec_hash: &str,
    mut nodes: Vec<NodeGeometry>,
    frames: Vec<FrameGeometry>,
    mut edges: Vec<EdgeGeometry>,
    trunks: Vec<TrunkGeometry>,
    settings: &RenderSettings,
    tags: &TagSettings,
    notes: Vec<String>,
    reach: [f64; 2],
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
    extend(reach[0], reach[1]);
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
    // Types in use: of nodes, of typed containers and of typed rows, columns and areas of the grid, which a table draws
    // as no frame.
    let bands = spec.grid.iter().flat_map(|grid| grid.rows.iter().chain(&grid.columns).chain(&grid.areas));
    let geometry_types: Vec<String> = nodes
        .iter()
        .map(|node| node.node_type.clone())
        .chain(nodes.iter().flat_map(|node| node.children.iter().flat_map(|children| &children.items)).filter_map(|child| child.node_type.clone()))
        .chain(frames.iter().filter_map(|frame| frame.frame_type.clone()))
        .chain(bands.filter_map(|band| band.band_type.clone()))
        .collect();
    let line_types: Vec<String> = edges.iter().filter_map(|edge| edge.kind.clone()).collect();
    let (legend, legend_bottom) = build_legend(
        &geometry_types,
        &line_types,
        &legend_tags(spec, &nodes),
        bottom + settings.legend_gap_pixels,
        width,
        settings,
        &TagSizes::of(tags),
    );
    let height = round(legend_bottom.unwrap_or(bottom) + settings.canvas_margin_pixels);
    for (edge, relation) in edges.iter_mut().zip(&spec.relations) {
        edge.hint = relation.hint.clone();
    }
    for note in notes {
        crate::notes::say(format!("note: {note}"));
    }
    let tags = tag_styles(spec, &nodes, tags);
    let geometry = GeometryFile {
        format_version: GEOMETRY_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: spec_hash.to_string(),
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
            .filter(|(kind, _)| nodes_have_type(&geometry_types, kind) || nodes_have_type(&line_types, kind))
            .map(|(kind, style)| (kind.clone(), style.clone()))
            .collect(),
        style: spec.style.clone(),
        trunks,
        activations: Vec::new(),
        gantt: None,
        tags,
        grid: None,
    };
    check_geometry(&geometry)?;
    Ok(geometry)
}

/// How far a stand-in line keeps off every node box but its two ends, rails.
const STAND_IN_CLEARANCE: f64 = 1.0;
/// A bend of a stand-in line costs as much as this many rails of its length.
const STAND_IN_BEND: f64 = 8.0;

/// The line drawn for an unrouted relation: the fallback line when it runs through no node box, else the shortest
/// line of the fewest bends — up to three — from the middle of a side of the source to the middle of a side of the
/// target that keeps `STAND_IN_CLEARANCE` off every other box and does not run through its own two. The search
/// penalises unrouted relations; the stand-in only keeps the picture readable. The fallback line when no such line
/// exists.
fn stand_in_route(boxes: &[Rect], source: usize, target: usize) -> Vec<(f64, f64)> {
    let fallback = fallback_route(&boxes[source], &boxes[target]);
    let inside = |point: (f64, f64), node: &Rect, margin: f64| {
        point.0 > node.x0 - margin + 1e-6 && point.0 < node.x1 + margin - 1e-6 && point.1 > node.y0 - margin + 1e-6 && point.1 < node.y1 + margin - 1e-6
    };
    // A piece is clear when no point along it stands inside a box: probed at the box edges it passes and between.
    let piece_clear = |a: (f64, f64), b: (f64, f64)| {
        boxes.iter().enumerate().all(|(index, node)| {
            let margin = if index == source || index == target { 0.0 } else { STAND_IN_CLEARANCE };
            let (low, high) = if a.0 == b.0 { (a.1.min(b.1), a.1.max(b.1)) } else { (a.0.min(b.0), a.0.max(b.0)) };
            let edges = if a.0 == b.0 { [node.y0 - margin, node.y1 + margin] } else { [node.x0 - margin, node.x1 + margin] };
            let mut probes = vec![low, high, (low + high) / 2.0];
            for edge in edges {
                for probe in [edge - 0.5, edge + 0.5] {
                    if probe > low && probe < high {
                        probes.push(probe);
                    }
                }
            }
            probes.into_iter().all(|along| {
                let point = if a.0 == b.0 { (a.0, along) } else { (along, a.1) };
                !inside(point, node, margin)
            })
        })
    };
    let clear = |points: &[(f64, f64)]| points.windows(2).all(|pair| piece_clear(pair[0], pair[1]));
    if clear(&fallback) {
        return fallback;
    }
    // The middle of each side — right, bottom, left, top — and the way out of it.
    let ports = |node: &Rect| {
        let (x, y) = ((node.x0 + node.x1) / 2.0, (node.y0 + node.y1) / 2.0);
        [((node.x1, y), (1.0, 0.0)), ((x, node.y1), (0.0, 1.0)), ((node.x0, y), (-1.0, 0.0)), ((x, node.y0), (0.0, -1.0))]
    };
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for node in boxes {
        xs.extend([node.x0 - STAND_IN_CLEARANCE, node.x1 + STAND_IN_CLEARANCE, (node.x0 + node.x1) / 2.0]);
        ys.extend([node.y0 - STAND_IN_CLEARANCE, node.y1 + STAND_IN_CLEARANCE, (node.y0 + node.y1) / 2.0]);
    }
    let cost = |points: &[(f64, f64)]| {
        let length: f64 = points.windows(2).map(|pair| (pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs()).sum();
        length + (points.len() - 2) as f64 * STAND_IN_BEND
    };
    // Leaves along `out`, ends along `into`: each piece goes the way of its axis, never back into its own end.
    let fits = |points: &[(f64, f64)], out: (f64, f64), into: (f64, f64)| {
        let step = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0, b.1 - a.1);
        let (first, last) = (step(points[0], points[1]), step(points[points.len() - 2], points[points.len() - 1]));
        let along = |piece: (f64, f64), way: (f64, f64)| piece.0 * way.0 + piece.1 * way.1 > 1e-6 && (piece.0 * way.1 - piece.1 * way.0).abs() < 1e-6;
        along(first, out) && along(last, into) && points.windows(2).all(|pair| (pair[0].0 - pair[1].0).abs() + (pair[0].1 - pair[1].1).abs() > 1e-6)
    };
    let mut best: Option<(f64, Vec<(f64, f64)>)> = None;
    for (start, out) in ports(&boxes[source]) {
        for (end, back) in ports(&boxes[target]) {
            let into = (-back.0, -back.1);
            let first_horizontal = out.1 == 0.0;
            let last_horizontal = into.1 == 0.0;
            let mut shapes: Vec<Vec<(f64, f64)>> = Vec::new();
            match (first_horizontal, last_horizontal) {
                (true, true) => {
                    shapes.push(vec![start, end]);
                    shapes.extend(xs.iter().map(|&x| vec![start, (x, start.1), (x, end.1), end]));
                }
                (false, false) => {
                    shapes.push(vec![start, end]);
                    shapes.extend(ys.iter().map(|&y| vec![start, (start.0, y), (end.0, y), end]));
                }
                (true, false) => {
                    shapes.push(vec![start, (end.0, start.1), end]);
                    for &x in &xs {
                        shapes.extend(ys.iter().map(|&y| vec![start, (x, start.1), (x, y), (end.0, y), end]));
                    }
                }
                (false, true) => {
                    shapes.push(vec![start, (start.0, end.1), end]);
                    for &y in &ys {
                        shapes.extend(xs.iter().map(|&x| vec![start, (start.0, y), (x, y), (x, end.1), end]));
                    }
                }
            }
            for shape in shapes {
                if !fits(&shape, out, into) || !clear(&shape) {
                    continue;
                }
                let price = cost(&shape);
                if best.as_ref().is_none_or(|(least, _)| price < *least) {
                    best = Some((price, shape));
                }
            }
        }
    }
    best.map_or(fallback, |(_, shape)| shape)
}

/// The fallback line of an unrouted relation: from the middle of the source side facing the target to the middle
/// of the facing target side, with one jog halfway.
fn fallback_route(source: &Rect, target: &Rect) -> Vec<(f64, f64)> {
    let center =
        |node: &Rect| ((node.x0 + node.x1) / 2.0, (node.y0 + node.y1) / 2.0);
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

/// The tags the legend lists: every tag a node carries, in the order of the tags of the spec, each with its place
/// among them — when some tag of the spec has a meaning. None otherwise.
fn legend_tags<'a>(spec: &'a DiagramSpec, nodes: &[NodeGeometry]) -> Vec<(usize, &'a SpecTag)> {
    if spec.tags.iter().all(|tag| tag.description.is_none()) {
        return Vec::new();
    }
    let carried: std::collections::BTreeSet<usize> =
        nodes.iter().flat_map(|node| node.tags.iter().flat_map(|tags| &tags.plates)).map(|plate| plate.index).collect();
    carried.into_iter().map(|index| (index, &spec.tags[index])).collect()
}

/// The length of the sample line of a type with a relation look in the legend: long enough for both its heads and a
/// bare piece of line between them, which shows a few dashes of a dashed or a dotted line. None for a type without a
/// relation look.
fn legend_line_length(kind: &str, settings: &RenderSettings) -> Option<f64> {
    let style = settings.node_types.get(kind)?;
    let look = crate::looks::LineLook::of(kind, style)?;
    let [start, end] = look.head_reach();
    let dashes = crate::looks::line_dash_period(style.look.line.unwrap_or_default()).map_or(0.0, |period| period * text::LEGEND_LINE_DASHES);
    Some(text::LEGEND_LINE_LENGTH.max((start + end + text::LEGEND_LINE_BARE.max(dashes)).ceil()))
}

/// What a legend item shows of a type: its label, the look of its swatch — colours, mark, border, CSS — when the
/// type's boxes give one, the look of its line — colours, width, line, heads, band — when its relations do.
fn legend_key(style: &NodeTypeStyle, swatch: bool, line: bool) -> String {
    let shape = style.shape().map(|shape| shape.key());
    let boxes = swatch.then(|| (&style.light, &style.dark, &style.icon_svg, style.look.line, shape));
    let lines = (line && style.relation().is_some()).then(|| (&style.look, style.look.band.map(|_| (&style.light, &style.dark))));
    serde_json::json!([style.legend, boxes, lines, style.css]).to_string()
}

/// A mark of the legend: the swatch and the sample line of a look of a type, or the plate of a tag.
enum LegendMark<'a> {
    Look { kind: &'a str, swatch: bool, line: Option<f64> },
    Tag { index: usize, tag: &'a SpecTag },
}

/// Legend of the types in use: a title and items left to right across the canvas width, on one row while they fit and
/// on the next row when the next item does not; a type relations carry shows a sample of their line, and a type only
/// relations carry follows the types of the nodes. The tags follow in the same flow, each its plate and its meaning,
/// the plate centred where a swatch of a type stands. The marks of one caption — looks and plates alike — are one
/// item: side by side at the place of the first, `legend_group_gap_pixels` apart, the caption once after the last.
fn build_legend(
    used_types: &[String],
    line_types: &[String],
    tags: &[(usize, &SpecTag)],
    top: f64,
    width: f64,
    settings: &RenderSettings,
    plates: &TagSizes,
) -> (Option<LegendGeometry>, Option<f64>) {
    let order = |kind: &&str| (settings.node_types[*kind].order, kind.to_string());
    let mut types: Vec<&str> = settings
        .node_types
        .keys()
        .map(String::as_str)
        .filter(|kind| nodes_have_type(used_types, kind) && !settings.node_types[*kind].legend.is_empty())
        .collect();
    types.sort_by_key(order);
    // The types only relations carry: after the types of the nodes.
    let mut lines: Vec<&str> = settings
        .node_types
        .keys()
        .map(String::as_str)
        .filter(|kind| nodes_have_type(line_types, kind) && !nodes_have_type(used_types, kind) && !settings.node_types[*kind].legend.is_empty())
        .collect();
    lines.sort_by_key(order);
    // One item per look under one label, whichever types and elements give it: the first by legend place and id.
    let mut keys = BTreeSet::new();
    types.retain(|kind| keys.insert(legend_key(&settings.node_types[*kind], true, nodes_have_type(line_types, kind))));
    lines.retain(|kind| keys.insert(legend_key(&settings.node_types[*kind], false, true)));
    if types.is_empty() && lines.is_empty() {
        return (None, None);
    }
    let left = settings.canvas_margin_pixels;
    let title_y = round(top + text::LEGEND_TITLE_FONT);
    let mut x = left;
    let mut baseline = title_y + text::LEGEND_TITLE_GAP;
    let right = width - settings.canvas_margin_pixels;
    // Every look and every tag is a mark with a caption: a look the label of its type, a tag its meaning. A type its
    // relations carry shows a sample of their line, beside its swatch or alone.
    let looks = types.into_iter().map(|kind| (kind, true)).chain(lines.into_iter().map(|kind| (kind, false))).map(|(kind, swatch)| {
        let line = nodes_have_type(line_types, kind).then(|| legend_line_length(kind, settings)).flatten();
        let width = match (swatch, line) {
            (true, None) => text::LEGEND_SWATCH_WIDTH,
            (true, Some(line)) => text::LEGEND_SWATCH_WIDTH + text::LEGEND_SWATCH_GAP + line,
            (false, line) => line.unwrap_or(text::LEGEND_LINE_LENGTH),
        };
        (settings.node_types[kind].legend.as_str(), LegendMark::Look { kind, swatch, line }, width)
    });
    let plated = tags.iter().map(|&(index, tag)| (tag.description.as_deref().unwrap_or_default(), LegendMark::Tag { index, tag }, plates.plate_width(tag)));
    // The marks of one caption, of any kind, are one group at the place of the first, in their own order; a tag
    // without a meaning is a group of its own.
    let mut groups: Vec<(&str, Vec<(LegendMark, f64)>)> = Vec::new();
    for (caption, mark, mark_width) in looks.chain(plated) {
        match groups.iter_mut().find(|(other, _)| !caption.is_empty() && *other == caption) {
            Some((_, marks)) => marks.push((mark, mark_width)),
            None => groups.push((caption, vec![(mark, mark_width)])),
        }
    }
    let gap = settings.legend_group_gap_pixels;
    let (mut items, mut tag_items) = (Vec::new(), Vec::new());
    for (caption, marks) in groups {
        let last = marks.len() - 1;
        // The last mark takes the caption after it.
        let widths: Vec<f64> =
            marks.iter().enumerate().map(|(place, (_, mark_width))| text::legend_mark_item_width(*mark_width, if place == last { caption } else { "" })).collect();
        let group_width = widths.iter().sum::<f64>() + last as f64 * gap;
        // A group that does not fit the rest of the row starts the next one whole; only a group wider than a row
        // breaks, a mark at a time, its caption staying with its last mark.
        if x > left && x + group_width > right {
            x = left;
            baseline += text::LEGEND_LINE_GAP;
        }
        let breaks = group_width > right - left;
        // What the caption names, for the hover to light every member of the group: its types and its tags.
        let named = |look: bool| -> Vec<String> {
            let names = marks.iter().filter_map(|(mark, _)| match mark {
                LegendMark::Look { kind, .. } if look => Some(kind.to_string()),
                LegendMark::Tag { tag, .. } if !look => Some(tag.id.clone()),
                _ => None,
            });
            match last {
                0 => Vec::new(),
                _ => names.collect(),
            }
        };
        let (kinds, tag_ids) = (named(true), named(false));
        for (place, ((mark, mark_width), item_width)) in marks.iter().zip(widths).enumerate() {
            if breaks && x > left && x + item_width > right {
                x = left;
                baseline += text::LEGEND_LINE_GAP;
            }
            let captioned = place == last;
            let caption = if captioned { caption.to_string() } else { String::new() };
            match *mark {
                LegendMark::Look { kind, swatch, line } => items.push(LegendItemGeometry {
                    node_type: kind.to_string(),
                    label: caption,
                    x: round(x),
                    baseline: round(baseline),
                    line,
                    swatch,
                    kinds: if captioned { kinds.clone() } else { Vec::new() },
                }),
                LegendMark::Tag { index, tag } => {
                    let plate_top = baseline - text::LEGEND_SWATCH_RISE + (text::LEGEND_SWATCH_HEIGHT - plates.plate_height) / 2.0;
                    tag_items.push(LegendTagGeometry {
                        // The legend shows no hints.
                        plate: PlateGeometry { hint: None, ..plate_geometry(tag, index, [x, plate_top], plates) },
                        description: caption,
                        x: round(x + mark_width + text::LEGEND_SWATCH_GAP),
                        baseline: round(baseline),
                        kinds: if captioned { kinds.clone() } else { Vec::new() },
                        tags: if captioned { tag_ids.clone() } else { Vec::new() },
                    });
                }
            }
            x += item_width + if captioned { text::LEGEND_ITEM_GAP } else { gap };
        }
    }
    (
        Some(LegendGeometry {
            title: settings.legend_title.clone(),
            x: left,
            title_y,
            items,
            tags: tag_items,
            // The flow stands an item gap past the last item.
            end: round(x - text::LEGEND_ITEM_GAP),
        }),
        Some(baseline + 4.0),
    )
}

/// Integrity check: numbers are finite, names unique, relation ends exist, every relation has a segment.
fn check_geometry(geometry: &GeometryFile) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut ids = crate::hashing::HashSet::default();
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
pub(crate) mod tests {
    use super::*;

    /// A relation of `points` with a label whose plate is `label` — x, y, width, height —, pixels.
    pub(crate) fn labelled(id: &str, points: Vec<[f64; 2]>, label: [f64; 4]) -> EdgeGeometry {
        serde_json::from_value(serde_json::json!({
            "id": id, "from": "a", "to": "b", "variant": "default", "points": points,
            "label": {"text": id, "x": label[0], "y": label[1], "width": label[2], "height": label[3], "size": 8}
        }))
        .unwrap()
    }

    /// The line of an unrouted relation runs through no node: with a node between the two ends, the stand-in goes
    /// round it, off its box, and leaves and enters the ends at the middles of their sides.
    #[test]
    fn a_stand_in_line_goes_round_a_node_between_its_ends() {
        let node = |x0: f64, y0: f64| Rect { x0, y0, x1: x0 + 10.0, y1: y0 + 6.0 };
        let boxes = [node(0.0, 0.0), node(20.0, 0.0), node(40.0, 0.0)];
        let straight = fallback_route(&boxes[0], &boxes[2]);
        let crosses = |points: &[(f64, f64)], rect: &Rect| {
            points.windows(2).any(|pair| {
                let (low_x, high_x) = (pair[0].0.min(pair[1].0), pair[0].0.max(pair[1].0));
                let (low_y, high_y) = (pair[0].1.min(pair[1].1), pair[0].1.max(pair[1].1));
                low_x < rect.x1 + STAND_IN_CLEARANCE && high_x > rect.x0 - STAND_IN_CLEARANCE && low_y < rect.y1 + STAND_IN_CLEARANCE && high_y > rect.y0 - STAND_IN_CLEARANCE
            })
        };
        assert!(crosses(&straight, &boxes[1]), "the fallback line runs through the middle node");
        let stand_in = stand_in_route(&boxes, 0, 2);
        assert!(!crosses(&stand_in, &boxes[1]), "{stand_in:?}");
        // Round the middle node by the nearest way: out of a long side of each end, two bends, one rail off it.
        assert_eq!(stand_in, [(5.0, 6.0), (5.0, 7.0), (45.0, 7.0), (45.0, 6.0)]);
        // Nothing between the ends: the fallback line as it was.
        assert_eq!(stand_in_route(&boxes[..2], 0, 1), fallback_route(&boxes[0], &boxes[1]));
    }

    /// A table of three rows — the middle one empty — by two columns, one cell empty: a separator on every border
    /// between two rows or two columns, across the whole table; the outer rectangle holds the strips and every cell;
    /// a title cell is as long as its band; the empty cell is the meeting of its row and its column, as high as its
    /// row and as wide as its column, and holds no node; the empty row is a thin band of its title cell.
    #[test]
    fn a_table_separates_its_bands_and_keeps_its_empty_cells() {
        let spec = crate::spec::tests::spec_from_json(&crate::slots::tests::TABLE.replace(
            r#"{"id":"port","label":"Port authority"}"#,
            r#"{"id":"idle","label":"Idle"},{"id":"port","label":"Port authority"}"#,
        ));
        let settings = crate::settings::Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        (genes.row, genes.column) = (vec![0, 1, 0], vec![0, 1, 1]);
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
        let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
        let grid = grid_geometry(&spec, &graph, &layout, &sizes, &|container| container).expect("a table");
        let title = |id: &str| grid.titles.iter().find(|title| title.id == id).unwrap();
        let cell = |id: &str| {
            let frame = &layout.frames[graph.containers.iter().position(|container| container.id == id).unwrap()];
            [frame.x0, frame.y0, frame.x1, frame.y1].map(|rails| round(rails * sizes.rail_pixels))
        };
        let (crew, idle, port, load, fly) = (title("crew"), title("idle"), title("port"), title("load"), title("fly"));
        let (right, bottom) = (grid.x + grid.width, grid.y + grid.height);
        // Two borders between rows and one between columns, each across the whole table, in the line of the grid; the
        // borders of the strips solid.
        let points = |lines: &[GridLine]| lines.iter().map(|line| line.points).collect::<Vec<_>>();
        assert_eq!(
            points(&grid.separators),
            [[[grid.x, idle.y], [right, idle.y]], [[grid.x, port.y], [right, port.y]], [[fly.x, grid.y], [fly.x, bottom]]]
        );
        assert!(grid.separators.iter().all(|separator| separator.line == crate::spec::LineStyle::Dashed));
        assert_eq!(points(&grid.rules), [[[grid.cells[0], grid.y], [grid.cells[0], bottom]], [[grid.x, grid.cells[1]], [right, grid.cells[1]]]]);
        assert!(grid.rules.iter().all(|rule| rule.line == crate::spec::LineStyle::Solid));
        // A column title stands in the middle of its column's width.
        let side_gaps = |title: &BandTitleGeometry| [title.text.x - title.x, title.x + title.width - title.text.x - title.text.width];
        for title in [load, fly] {
            let [before, after] = side_gaps(title);
            assert!((before - after).abs() <= 1.0, "{}: {before} {after}", title.id);
        }
        // The strips and the cells inside the outer rectangle; the title cells on their bands.
        assert!(grid.x < grid.cells[0] && grid.y < grid.cells[1]);
        for id in ["crew/load", "crew/fly", "port/fly"] {
            let [x0, y0, x1, y1] = cell(id);
            assert!(x0 >= grid.cells[0] && y0 >= grid.cells[1] && x1 <= right && y1 <= bottom, "{id}");
        }
        assert_eq!([crew.y, crew.y + crew.height], [cell("crew/load")[1], cell("crew/load")[3]]);
        assert_eq!([fly.x, fly.x + fly.width], [cell("port/fly")[0], cell("port/fly")[2]]);
        assert_eq!((crew.x, crew.width, load.y, load.height), (grid.x, grid.cells[0] - grid.x, grid.y, grid.cells[1] - grid.y));
        assert_eq!((crew.y + crew.height, idle.y + idle.height, port.y + port.height), (idle.y, port.y, bottom));
        // The empty cell of the port and the load: the row of the port by the column of the load, with no node in it.
        let empty = [load.x, port.y, load.x + load.width, port.y + port.height];
        assert_eq!([empty[1], empty[3]], [cell("port/fly")[1], cell("port/fly")[3]]);
        assert_eq!([empty[0], empty[2]], [cell("crew/load")[0], cell("crew/load")[2]]);
        for node in &layout.node_boxes {
            let [x0, y0, x1, y1] = [node.x0, node.y0, node.x1, node.y1].map(|rails| rails * sizes.rail_pixels);
            assert!(x1 <= empty[0] || x0 >= empty[2] || y1 <= empty[1] || y0 >= empty[3]);
        }
        // The empty row: its title cell alone, at least as high as its title needs.
        let table = sizes.table.as_ref().unwrap();
        assert!(idle.height >= table.row_needs[1] - 0.01 && idle.height < crew.height);
        assert_eq!((crew.cells.len(), idle.cells.len(), fly.cells.len()), (2, 0, 2));
        assert_eq!(load.step.as_deref(), Some("1"));
        assert_eq!(load.lines, ["Load"]);
    }

    /// A rich title cell is laid out as the head of a node: the picture at the left, the title beside it, the
    /// description under the title, all inside the cell, the picture and the text each in the middle of the row's
    /// height, and the row at least as
    /// high as the picture with its paddings. A dashed band draws the lines above and below it dashed, the border of
    /// the strip among them; the other lines keep the line of the grid. A typed band tints the table across, its title
    /// cell with it; an untyped one does not.
    #[test]
    fn a_rich_title_cell_holds_its_picture_and_description_and_a_typed_band_tints_its_row() {
        let rich = r#"{"id":"crew","label":"Crew","type":"external","line":"dashed","picture":"wing","description":"flies the cargo from the outer pier"}"#;
        let spec = crate::spec::tests::spec_from_json(&crate::slots::tests::TABLE.replace(r#"{"id":"crew","label":"Crew"}"#, rich));
        let settings = crate::settings::Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        (genes.row, genes.column) = (vec![0, 1, 0], vec![0, 1, 1]);
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
        let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
        let grid = grid_geometry(&spec, &graph, &layout, &sizes, &|container| container).expect("a table");
        let table = sizes.table.as_ref().unwrap();
        let (crew, port) = (&grid.titles[0], &grid.titles[1]);
        let pad = table.padding;
        let picture = crew.picture.as_ref().expect("a picture");
        assert_eq!(picture.size, text::picture_side(sizes.base_slot_pixels));
        // A title with a picture is the head of a node: the picture at the left of a row's cell, the text beside it.
        assert_eq!(picture.x, crew.x + pad);
        assert!(picture.y >= crew.y + pad);
        assert_eq!(crew.text.x, picture.x + picture.size + text::NODE_PICTURE_PAD);
        let description = crew.description.as_ref().expect("a description");
        assert_eq!(description.x, crew.text.x);
        assert!(description.y > crew.text.y + crew.text.height && description.size < crew.text.size);
        assert!(crew.description_lines.len() > 1, "{:?}", crew.description_lines);
        assert!(description.y + description.height <= crew.y + crew.height && crew.text.x + crew.text.width <= crew.x + crew.width);
        assert!(crew.height >= picture.size + 2.0 * pad);
        // The picture and the text block each stand in the middle of the row's height.
        assert!(((picture.y - crew.y) - (crew.y + crew.height - picture.y - picture.size)).abs() <= 1.0);
        let text_bottom = description.y + description.height;
        assert!(((crew.text.y - crew.y) - (crew.y + crew.height - text_bottom)).abs() <= 1.0);
        assert_eq!((port.picture.is_none(), port.description.is_none()), (true, true));
        // The crew is the first row and dashed: the line under it and the border of the strip above it are dashed;
        // the line between the columns and the border of the strip of the row titles keep theirs.
        use crate::spec::LineStyle::{Dashed, Solid};
        let horizontal = |line: &&GridLine| line.points[0][1] == line.points[1][1];
        let crew_lines: Vec<_> = grid.separators.iter().chain(&grid.rules).filter(horizontal).map(|line| line.line).collect();
        assert_eq!(crew_lines, [Dashed, Dashed]);
        let others: Vec<_> = grid.separators.iter().chain(&grid.rules).filter(|line| !horizontal(line)).map(|line| line.line).collect();
        assert_eq!(others, [spec.grid.as_ref().unwrap().border, Solid]);
        // The tint of the crew: across the table under the strip of the column titles, its corners not on the table's.
        assert_eq!(grid.tints.len(), 1);
        let tint = &grid.tints[0];
        assert_eq!((tint.x, tint.y, tint.width, tint.height), (grid.x, crew.y, grid.width, crew.height));
        assert_eq!((tint.band_type.as_str(), tint.rounded), ("external", [false; 4]));
        assert_eq!(tint.cells, crew.cells);
    }

    /// The table of a grid of one dimension drawn as a table: a table of rows has the strip of the row titles alone,
    /// a table of columns the strip of the column titles alone; the cells start at the outer border on the other side.
    #[test]
    fn a_table_of_one_dimension_has_one_strip() {
        let table_of = |json: &str, slots: [Vec<i32>; 2]| {
            let spec = crate::spec::tests::spec_from_json(json);
            let settings = crate::settings::Settings::for_tests();
            let graph = DiagramGraph::from_spec(&spec).unwrap();
            let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
            let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
            [genes.row, genes.column] = slots;
            let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
            let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
            let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
            let strips = sizes.table.as_ref().map(|table| (table.left_strip, table.top_strip)).expect("a table");
            (grid_geometry(&spec, &graph, &layout, &sizes, &|container| container).expect("a table"), strips)
        };
        let nodes = |dimension: &str| {
            format!(
                r#""nodes":[{{"id":"pilot","name":"Pilot","{dimension}":"crew"}},{{"id":"crane","name":"Crane","{dimension}":"port"}}],
                   "relations":[{{"from":"pilot","to":"crane"}}]"#
            )
        };
        let bands = r#"[{"id":"crew","label":"Crew"},{"id":"port","label":"Port authority"}],"drawing":"table""#;
        let (rows, (left, top)) = table_of(&format!(r#"{{"grid":{{"rows":{bands}}},{}}}"#, nodes("row")), [vec![0, 1], vec![0, 0]]);
        assert!(left > 0.0 && top == 0.0);
        assert!(rows.cells[0] > rows.x && rows.cells[1] == rows.y);
        assert_eq!(rows.rules.iter().map(|rule| rule.points).collect::<Vec<_>>(), [[[rows.cells[0], rows.y], [rows.cells[0], rows.y + rows.height]]]);
        assert_eq!((rows.titles.len(), rows.titles.iter().all(|title| title.row)), (2, true));
        let (columns, (left, top)) = table_of(&format!(r#"{{"grid":{{"columns":{bands}}},{}}}"#, nodes("column")), [vec![0, 0], vec![0, 1]]);
        assert!(left == 0.0 && top > 0.0);
        assert!(columns.cells[0] == columns.x && columns.cells[1] > columns.y);
        assert_eq!(
            columns.rules.iter().map(|rule| rule.points).collect::<Vec<_>>(),
            [[[columns.x, columns.cells[1]], [columns.x + columns.width, columns.cells[1]]]]
        );
        assert_eq!((columns.titles.len(), columns.titles.iter().any(|title| title.row)), (2, false));
    }

    /// An area over the second row of three columns: the separator between the rows runs across the whole table,
    /// those between the columns stop at the area, and the title of the area stands in the top-left corner of its
    /// block, where a lane has its title.
    #[test]
    fn separators_run_in_pieces_around_an_area() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"grid":{"rows":[{"id":"r1"},{"id":"r2"}],"columns":[{"id":"c1"},{"id":"c2"},{"id":"c3"}],
                        "area_map":[". . .","core core core"]},
                "nodes":[{"id":"kiln","name":"Kiln","row":"r1","column":"c1"},{"id":"lathe","name":"Lathe","row":"r1","column":"c2"},
                         {"id":"glaze","name":"Glaze","row":"r1","column":"c3"},{"id":"store","name":"Store","area":"core"}],
                "relations":[{"from":"kiln","to":"store"}]}"#,
        );
        let settings = crate::settings::Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
        let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
        let grid = grid_geometry(&spec, &graph, &layout, &sizes, &|container| container).expect("a table");
        let core = graph.containers.iter().position(|container| container.id == "core").expect("the area core");
        let frame = &layout.frames[core];
        let [core_left, core_top] = [frame.x0, frame.y0].map(|rails| round(rails * sizes.rail_pixels));
        let (right, bottom) = (grid.x + grid.width, grid.y + grid.height);
        let points: Vec<[[f64; 2]; 2]> = grid.separators.iter().map(|line| line.points).collect();
        let r2 = grid.titles.iter().find(|title| title.id == "r2").unwrap();
        let [c2, c3] = ["c2", "c3"].map(|id| grid.titles.iter().find(|title| title.id == id).unwrap().x);
        assert_eq!(points, [[[grid.x, r2.y], [right, r2.y]], [[c2, grid.y], [c2, core_top]], [[c3, grid.y], [c3, core_top]]]);
        assert!(core_top < bottom && core_top == r2.y);
        let [title] = &grid.areas[..] else { panic!("one area title: {:?}", grid.areas) };
        assert_eq!((title.id.as_str(), title.lines.as_slice(), title.cells.as_slice()), ("core", &["core".to_string()][..], &[core][..]));
        assert_eq!([title.x, title.y], [core_left + text::FRAME_TITLE_INSET, core_top + sizes.cell_room.title_inset]);
    }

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
        let sizes = RailSizes::new(&spec, &crate::settings::Settings::for_tests().sizes, &crate::settings::Settings::for_tests().tags, &crate::settings::Settings::for_tests().grid);
        let mut nodes: Vec<NodeGeometry> = spec
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let place = [40.0 + 300.0 * index as f64, 20.0, 240.0, 72.0];
                node_geometry(node, &spec.tags, place, [72.0, 72.0], text::NAME_ON_ONE_LINE, &sizes.node_content[index], &sizes.content)
            })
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
    fn a_child_of_an_unknown_type_is_named_with_its_node() {
        let settings = Settings::for_tests();
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "nodes": [{"id": "dock", "name": "Dock", "children": [{"name": "Crane", "type": "backend"}, {"name": "Tug", "type": "boat"}]}]
        }))
        .unwrap();
        let error = check_types(&spec, &settings.render).unwrap_err();
        assert!(error.starts_with("node dock: child 2: type \"boat\" is not defined in node.types.toml"), "{error}");
    }

    /// A tag takes the palette entry of its place among the tags of the diagram, the first again past the last; a
    /// tag with a colour takes it in both themes; the text is the one of higher contrast.
    #[test]
    fn tags_take_the_palette_by_their_place() {
        let settings = Settings::for_tests();
        let palette = settings.tags.palette_light.len();
        let mut tags: Vec<serde_json::Value> = (0..=palette).map(|index| serde_json::json!({"id": format!("t{index}"), "label": "t"})).collect();
        tags[1]["color"] = serde_json::json!("#fde68a");
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "tags": tags,
            "nodes": [{"id": "dock", "name": "Dock", "tags": ["t0", "t1", format!("t{palette}")]}]
        }))
        .unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let height = sizes.node_content[0].box_height as f64 * sizes.rail_pixels;
        let node = node_geometry(&spec.nodes[0], &spec.tags, [0.0, 0.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, &sizes.node_content[0], &sizes.content);
        let plates = &node.tags.as_ref().unwrap().plates;
        assert_eq!(plates.iter().map(|plate| plate.index).collect::<Vec<_>>(), [0, 1, palette]);
        assert!(plates.iter().all(|plate| plate.x >= text::NODE_TABLE_PADDING && plate.y + plate.height <= height - settings.sizes.content_bottom_pixels));
        let styles = tag_styles(&spec, &[node], &settings.tags);
        assert_eq!(styles.iter().map(|style| style.index).collect::<Vec<_>>(), [0, 1, palette]);
        assert_eq!(styles[2].fill, styles[0].fill);
        assert_eq!(styles[0].fill, [settings.tags.palette_light[0].clone(), settings.tags.palette_dark[0].clone()]);
        assert_eq!(styles[1].fill, ["#fde68a".to_string(), "#fde68a".to_string()]);
        assert_eq!(styles[1].text, [settings.tags.text_dark.clone(), settings.tags.text_dark.clone()]);
        assert_eq!(styles[0].text[0], settings.tags.text_light);
    }

    /// In a grown slot a node picture keeps the size it has in the slot of the model, centred in its node, and the
    /// texts of a plain node stand in the room of the model's slot centred in the node. Tags beside a picture start
    /// where the texts start and end on the bottom room of the node.
    #[test]
    fn pictures_keep_their_size_in_a_grown_slot() {
        let settings = Settings::for_tests();
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "tags": [{"id": "pub", "label": "public"}],
            "nodes": [
                {"id": "dock", "name": "Dock", "description": "berths ships", "technology": "Rust", "picture": "crate", "tags": ["pub"]},
                {"id": "crane", "name": "Crane", "picture": "crate"},
                {"id": "tug", "name": "Tug"}
            ]
        }))
        .unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let (base, slot) = (sizes.base_slot_pixels, sizes.node_height as f64 * sizes.rail_pixels);
        assert!(slot > base, "the slot grows");
        let side = text::picture_side(base);
        let place = |index: usize| {
            let height = sizes.node_content[index].box_height as f64 * sizes.rail_pixels;
            let room = if sizes.node_content[index].plain() { height } else { base };
            (node_geometry(&spec.nodes[index], &spec.tags, [48.0, 36.0, sizes.node_width_pixels, height], [room, base], sizes.name_fit, &sizes.node_content[index], &sizes.content), height)
        };
        let (crane, height) = place(1);
        let picture = crane.picture.as_ref().unwrap();
        assert_eq!((picture.size, picture.y), (side, 36.0 + (height - side) / 2.0));
        assert_eq!(crane.text_room, Some([36.0 + (slot - base) / 2.0, base]));
        let (dock, height) = place(0);
        let picture = dock.picture.as_ref().unwrap();
        assert_eq!((picture.size, picture.y), (side, 36.0 + (height - side) / 2.0));
        let plate = &dock.tags.as_ref().unwrap().plates[0];
        assert_eq!(plate.x, picture.x + side + text::NODE_PICTURE_PAD);
        assert_eq!(plate.y + plate.height, 36.0 + height - settings.sizes.content_bottom_pixels);
        assert_eq!(dock.text_room, None);
        assert_eq!(place(2).0.text_room, Some([36.0 + (slot - base) / 2.0, base]));
    }

    /// The children of a node stand across it between the paddings of a table, under its texts, in the order of the
    /// spec; their marks and texts stand inside their frames; a child takes its own type or its parent's border.
    #[test]
    fn children_stand_inside_their_node() {
        let settings = Settings::for_tests();
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "nodes": [{"id": "dock", "name": "Dock", "description": "berths ships", "type": "database", "children": [
                {"name": "Crane"}, {"name": "Berth planner", "description": "slots by hull", "type": "backend", "icon": "go", "href": "p.svg"}
            ]}]
        }))
        .unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let content = &sizes.node_content[0];
        let height = content.box_height as f64 * sizes.rail_pixels;
        let node = node_geometry(&spec.nodes[0], &spec.tags, [48.0, 36.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, content, &sizes.content);
        let children = node.children.unwrap();
        assert_eq!(children.x, 48.0 + text::NODE_TABLE_PADDING);
        assert_eq!(children.width, sizes.node_width_pixels - 2.0 * text::NODE_TABLE_PADDING);
        let [first, second] = [&children.items[0], &children.items[1]];
        assert_eq!(first.y, round(36.0 + content.tops[1]));
        assert_eq!(second.y, round(first.y + first.height + sizes.content.children.gap));
        assert!(second.y + second.height + settings.sizes.content_bottom_pixels <= 36.0 + height);
        assert!(first.name.y < first.y + first.height && first.y < first.name.y - first.name.size * CAP_HEIGHT);
        let description = second.description.as_ref().unwrap();
        assert!(description.y < second.y + second.height - sizes.content.children.padding + 1.0);
        assert!(second.mark_y >= second.y && second.mark_y + children.mark <= second.y + second.height);
        assert_eq!((first.tone.as_str(), first.stroke.as_str()), ("none-database", "database"));
        assert_eq!((second.tone.as_str(), second.stroke.as_str()), ("backend-database", "backend"));
        assert_eq!(second.text_x, round(children.mark_x + children.mark + sizes.content.children.mark_gap));
        assert_eq!(first.text_x, children.mark_x);
    }

    #[test]
    fn the_legend_has_one_item_per_label_and_look() {
        let mut settings = Settings::for_tests();
        let types = serde_json::json!({"types": {
            "postgres": {"type": "database", "brand": "PostgreSQL 16"},
            "mysql": {"type": "database", "brand": "MySQL 8"},
            "old": {"type": "database", "light": {"fill": "#fef3c7"}},
            "hidden": {"type": "database", "legend": false},
            "call": {"legend": "Call", "color": "#2563eb"}
        }});
        settings.render.node_types = crate::cascade::engine_book().with_spec(&types, None).unwrap().node_types(&[]).unwrap();
        let items = |used: &[&str], lines: &[&str]| {
            let used: Vec<String> = used.iter().map(|kind| kind.to_string()).collect();
            let lines: Vec<String> = lines.iter().map(|kind| kind.to_string()).collect();
            build_legend(&used, &lines, &[], 100.0, 800.0, &settings.render, &TagSizes::of(&settings.tags)).0.map(|legend| legend.items).unwrap_or_default()
        };
        // Three types of one look and label: one item, of the first by place and id.
        let kinds: Vec<String> = items(&["postgres", "mysql", "database"], &[]).into_iter().map(|item| item.node_type).collect();
        assert_eq!(kinds, ["database"]);
        // Another fill under the same label: two swatches side by side, then the label once.
        let twins = items(&["database", "old"], &[]);
        let labels: Vec<&str> = twins.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["", "Storage"]);
        assert_eq!(twins[1].x, twins[0].x + text::LEGEND_SWATCH_WIDTH + settings.render.legend_group_gap_pixels);
        assert_eq!((twins[0].kinds.len(), twins[1].kinds.as_slice()), (0, ["database".to_string(), "old".to_string()].as_slice()));
        // A look of the label that only relations carry joins its group too, before a later label.
        let mixed: Vec<(String, String)> =
            items(&["database", "backend"], &["old"]).into_iter().map(|item| (item.node_type, item.label)).collect();
        assert_eq!(mixed[0].0, "backend");
        assert_eq!(mixed[1..].iter().map(|item| item.0.as_str()).collect::<Vec<_>>(), ["database", "old"]);
        // No label: no item.
        assert!(items(&["hidden"], &[]).is_empty());
        // A line of a type only relations carry is an item of its own.
        assert_eq!(items(&[], &["call"]).len(), 1);
    }

    #[test]
    fn legend_lists_types_of_nodes_and_containers_in_order() {
        let settings = Settings::for_tests();
        // `cloud` comes from a typed container only.
        let used = vec!["database".to_string(), "cloud".to_string(), "backend".to_string()];
        let (legend, _) = build_legend(&used, &[], &[], 100.0, 800.0, &settings.render, &TagSizes::of(&settings.tags));
        let kinds: Vec<String> = legend.unwrap().items.into_iter().map(|item| item.node_type).collect();
        assert_eq!(kinds, ["backend", "database", "cloud"]);
    }

    /// The legend lists the tags the nodes carry, in the order of the spec, after the types on their row while they
    /// fit, each plate centred on a swatch's middle; it lists none when no tag has a meaning.
    #[test]
    fn legend_lists_carried_tags_after_the_types() {
        let settings = Settings::for_tests();
        let spec: DiagramSpec = serde_json::from_value(serde_json::json!({
            "tags": [
                {"id": "night", "label": "night"},
                {"id": "idle", "label": "idle", "description": "carried by none"},
                {"id": "public", "label": "public", "description": "reachable from outside"}
            ],
            "nodes": [{"id": "dock", "name": "Dock", "type": "backend", "tags": ["public", "night"]}]
        }))
        .unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let content = &sizes.node_content[0];
        let height = content.box_height as f64 * sizes.rail_pixels;
        let node = node_geometry(&spec.nodes[0], &spec.tags, [48.0, 36.0, sizes.node_width_pixels, height], [72.0, 72.0], sizes.name_fit, content, &sizes.content);
        let tags = legend_tags(&spec, std::slice::from_ref(&node));
        assert_eq!(tags.iter().map(|(place, tag)| (*place, tag.id.as_str())).collect::<Vec<_>>(), [(0, "night"), (2, "public")]);
        let plates = TagSizes::of(&settings.tags);
        let used = vec!["backend".to_string()];
        let (legend, bottom) = build_legend(&used, &[], &tags, 100.0, 800.0, &settings.render, &plates);
        let legend = legend.unwrap();
        let types = legend.items[0].baseline;
        let [night, public] = [&legend.tags[0], &legend.tags[1]];
        assert_eq!(night.baseline, types);
        let backend = text::legend_mark_item_width(text::LEGEND_SWATCH_WIDTH, &settings.render.node_types["backend"].legend);
        assert_eq!((night.plate.x, night.description.as_str()), (legend.x + backend + text::LEGEND_ITEM_GAP, ""));
        assert_eq!(public.baseline, night.baseline);
        assert_eq!(public.plate.x, night.plate.x + text::legend_mark_item_width(night.plate.width, "") + text::LEGEND_ITEM_GAP);
        assert_eq!(public.x, round(public.plate.x + public.plate.width + text::LEGEND_SWATCH_GAP));
        let swatch_middle = night.baseline - text::LEGEND_SWATCH_RISE + text::LEGEND_SWATCH_HEIGHT / 2.0;
        assert_eq!(night.plate.y + night.plate.height / 2.0, swatch_middle);
        assert!(bottom.unwrap() > night.plate.y + night.plate.height);
        // A narrow legend puts the second tag on a row of its own.
        let (narrow, _) = build_legend(&used, &[], &tags, 100.0, public.plate.x + 2.0 * settings.render.canvas_margin_pixels, &settings.render, &plates);
        let narrow = narrow.unwrap();
        assert_eq!(narrow.tags[1].baseline, narrow.tags[0].baseline + text::LEGEND_LINE_GAP);
        // Without a meaning the legend has no tags.
        let mut plain = spec.clone();
        plain.tags.iter_mut().for_each(|tag| tag.description = None);
        assert!(legend_tags(&plain, std::slice::from_ref(&node)).is_empty());
    }

    /// Plates of one meaning are one item, as looks of one label are: side by side at the place of the first, the
    /// group gap apart, the meaning once after the last, which names every tag of the group; a look and a plate of one
    /// caption join too. A group that does not fit the rest of the row moves to the next one whole; only a group wider
    /// than a row breaks, its caption staying with its last plate.
    #[test]
    fn marks_of_one_caption_stand_together() {
        let settings = Settings::for_tests();
        let tag = |id: &str, description: &str| -> SpecTag {
            serde_json::from_value(serde_json::json!({"id": id, "label": id.repeat(3), "description": description})).unwrap()
        };
        let defined = [tag("aa", "Self"), tag("bb", "Other"), tag("cc", "Self"), tag("dd", "Storage")];
        let tags: Vec<(usize, &SpecTag)> = defined.iter().enumerate().collect();
        let plates = TagSizes::of(&settings.tags);
        let gap = settings.render.legend_group_gap_pixels;
        let used = vec!["backend".to_string(), "database".to_string()];
        let legend = |width: f64| build_legend(&used, &[], &tags, 100.0, width, &settings.render, &plates).0.unwrap();
        let wide = legend(2000.0);
        let order: Vec<(&str, &str)> = wide.tags.iter().map(|item| (item.plate.tag.as_str(), item.description.as_str())).collect();
        // `dd` joins the type of its caption, `database`, and stands first; `cc` right after `aa`, the meaning after it.
        assert_eq!(order, [("dd", "Storage"), ("aa", ""), ("cc", "Self"), ("bb", "Other")]);
        let [dd, aa, cc] = [&wide.tags[0], &wide.tags[1], &wide.tags[2]];
        assert_eq!(cc.plate.x, round(aa.plate.x + text::legend_mark_item_width(aa.plate.width, "") + gap));
        assert_eq!((cc.tags.as_slice(), aa.tags.len()), (["aa".to_string(), "cc".to_string()].as_slice(), 0));
        let database = wide.items.iter().find(|item| item.node_type == "database").unwrap();
        assert_eq!((database.label.as_str(), database.kinds.len()), ("", 0));
        assert_eq!(dd.plate.x, round(database.x + text::LEGEND_SWATCH_WIDTH + gap));
        assert_eq!((dd.kinds.as_slice(), dd.tags.as_slice()), (["database".to_string()].as_slice(), ["dd".to_string()].as_slice()));
        // A row that ends inside the group of `aa` and `cc`: the group moves to the next row whole.
        let margin = settings.render.canvas_margin_pixels;
        let moved = legend(cc.x + margin);
        let [aa, cc] = [&moved.tags[1], &moved.tags[2]];
        assert_eq!((aa.baseline, cc.baseline), (moved.items[0].baseline + text::LEGEND_LINE_GAP, aa.baseline));
        assert_eq!(aa.plate.x, margin);
        // A row narrower than the group: it breaks, the meaning with the last plate.
        let narrow = legend(2.0 * margin + aa.plate.width + gap);
        let [aa, cc] = [&narrow.tags[1], &narrow.tags[2]];
        assert_eq!((aa.plate.x, cc.plate.x, cc.baseline), (margin, margin, aa.baseline + text::LEGEND_LINE_GAP));
        assert_eq!(cc.description, "Self");
    }

    /// Relations of one look that meet at one port and carry one label show it once, beside their trunk, where the
    /// trunk holds the label; a trunk shorter than the label and its margins leaves each its own label beside its own
    /// branch. A relation of another label among them keeps its own.
    #[test]
    fn a_bundle_shows_one_label_where_its_trunk_holds_it() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"}],
               "fans":[{"id":"feed"}],
               "relations":[{"id":"ra","from":"a","to":"hub","fan":"feed","label":"sends the tallies"},
                            {"id":"rb","from":"b","to":"hub","fan":"feed","label":"sends the tallies"},
                            {"id":"rc","from":"c","to":"hub","fan":"feed","label":"sends the tallies"},
                            {"id":"rd","from":"d","to":"hub","fan":"feed","label":"asks"}],
               "flows":[{"id":"sources","kind":"column","items":["a","b","c","d"]}]}"#,
        );
        let settings = crate::settings::Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
        let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
        let geometry = crate::commands::pipeline::build_geometry(&spec, "", &graph, &layout, &sizes, &settings.render, &settings.tags, true).unwrap();
        let ends: Vec<[f64; 2]> = geometry.edges.iter().map(|edge| *edge.points.last().unwrap()).collect();
        assert!(ends.windows(2).all(|pair| pair[0] == pair[1]), "the fan meets at one port: {ends:?}");
        let texts: Vec<String> = geometry.edges.iter().filter_map(|edge| edge.label.as_ref()).map(|label| label.text.replace('\n', " ")).collect();
        // The fan forks one corner off the port: the trunk is shorter than «sends the tallies» and its margins.
        let margin = settings.labels.end_inset * sizes.rail_pixels;
        let label = geometry.edges[0].label.as_ref().expect("its own label").text_box.width;
        let fork = geometry.edges[0].points[1][0];
        assert!(ends[0][0] - fork < label + 2.0 * margin, "{:?}", geometry.edges[0].points);
        assert_eq!(texts.iter().filter(|text| *text == "sends the tallies").count(), 3, "{texts:?}");
        assert_eq!(texts.iter().filter(|text| *text == "asks").count(), 1, "{texts:?}");
        let keys = crate::looks::line_keys(&spec, &settings.render.node_types);
        assert!(crate::routing::pixel_labels::label_bundles(&graph, &keys, &geometry.edges, margin).iter().all(Vec::is_empty));
        // The same lines forking far enough from the port for the label and its margins: one bundle.
        let mut edges = geometry.edges.clone();
        let far = ends[0][0] - label - 2.0 * margin;
        for edge in edges.iter_mut().filter(|edge| edge.points.len() > 2) {
            edge.points[1][0] = far;
            edge.points[2][0] = far;
        }
        let bundles = crate::routing::pixel_labels::label_bundles(&graph, &keys, &edges, margin);
        assert_eq!(bundles[0], [0, 1, 2]);
        assert!(bundles[3].is_empty());
    }

    /// A fan into one node with a shared label and two relations with labels of their own: whether the lines of the
    /// fan meet on a trunk or reach the node from three sides, every own label is drawn on its relation and the shared
    /// label once, on a relation without a label of its own; the shared label stands for the other relations of its fan,
    /// those with labels of their own too, and an own label for its relation alone.
    #[test]
    fn a_fan_keeps_its_own_labels_and_draws_the_shared_one_once() {
        let spec = crate::spec::tests::spec_from_json(
            r#"{"nodes":[{"id":"hub","name":"Hub"},{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],
               "fans":[{"id":"feed","label":"shared feed"}],
               "relations":[{"id":"ra","from":"a","to":"hub","fan":"feed","label":"own of a"},
                            {"id":"rb","from":"b","to":"hub","fan":"feed","label":"own of b"},
                            {"id":"rc","from":"c","to":"hub","fan":"feed"}]}"#,
        );
        let settings = crate::settings::Settings::for_tests();
        let graph = DiagramGraph::from_spec(&spec).unwrap();
        let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        // The hub in the middle and the sources around it on three sides; then the sources in one column, beside it.
        for (rows, columns) in [(vec![1, 1, 0, 2], vec![1, 0, 1, 1]), (vec![1, 0, 1, 2], vec![1, 0, 0, 0])] {
            let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
            (genes.row, genes.column) = (rows, columns);
            let evaluation = crate::routing::evaluation::evaluate(&context, &genes, None);
            let layout = crate::drawing::compaction::compact_layout(&graph, &genes, &evaluation, &sizes, &settings.compaction);
            let geometry = crate::commands::pipeline::build_geometry(&spec, "", &graph, &layout, &sizes, &settings.render, &settings.tags, true).unwrap();
            let label = |id: &str| {
                let edge = geometry.edges.iter().find(|edge| edge.id == id).unwrap();
                edge.label.as_ref().map(|label| label.text.replace('\n', " "))
            };
            assert_eq!(label("ra").as_deref(), Some("own of a"), "{:?}", genes.row);
            assert_eq!(label("rb").as_deref(), Some("own of b"), "{:?}", genes.row);
            let shared: Vec<_> = geometry.edges.iter().filter_map(|edge| edge.label.as_ref()).filter(|label| label.text.replace('\n', " ") == "shared feed").collect();
            assert_eq!(shared.len(), 1, "{:?}", genes.row);
            assert_eq!(shared[0].stands_for, ["ra", "rb"], "{:?}", genes.row);
            let own = geometry.edges.iter().find(|edge| edge.id == "ra").and_then(|edge| edge.label.as_ref()).unwrap();
            assert!(own.stands_for.is_empty(), "{:?}", genes.row);
        }
    }
}
