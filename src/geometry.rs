//! Diagram geometry in pixels: compacted layout + spec → everything visible in the picture.
//! Node rectangles and their line fonts, frames and title positions, relation polylines port to port,
//! relation label plates, legend and canvas. The renderer (svg.rs) computes none of this.

use crate::compaction::CompactedLayout;
use crate::files::{
    EdgeGeometry, EdgeLabelGeometry, FrameGeometry, GEOMETRY_FORMAT_VERSION, GeometryFile,
    LegendGeometry, LegendItemGeometry, NodeGeometry, TextBoxGeometry,
};
use crate::graph::DiagramGraph;
use crate::settings::RenderSettings;
use crate::sizes::RailSizes;
use crate::spec::DiagramSpec;
use crate::text::{self, NodeText};

fn round(value: f64) -> f64 {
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
    let nodes: Vec<NodeGeometry> = spec
        .nodes
        .iter()
        .zip(&layout.node_boxes)
        .map(|(node, node_box)| {
            let (x, y) = (pixels(node_box.x0), pixels(node_box.y0));
            let width = pixels(node_box.x1) - x;
            let lines = text::node_lines(
                &NodeText {
                    name: &node.name,
                    description: node.description.as_deref(),
                    technology: node.technology.as_deref(),
                    has_icon: node.icon.is_some(),
                },
                width,
            );
            NodeGeometry {
                id: node.id.clone(),
                node_type: node.node_type.clone(),
                x,
                y,
                width,
                height: pixels(node_box.y1) - y,
                name: lines.name,
                description: lines.description,
                technology: lines.technology,
                icon: node.icon.clone(),
                href: node.href.clone(),
                line: node.line.unwrap_or_default(),
            }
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
            })
        })
        .collect::<Result<_, String>>()?;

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
    for note in notes {
        eprintln!("  note: {note}");
    }
    let geometry = GeometryFile {
        format_version: GEOMETRY_FORMAT_VERSION,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        spec_hash: spec_hash.to_string(),
        source_version: None,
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
    };
    check_geometry(&geometry)?;
    Ok(geometry)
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
