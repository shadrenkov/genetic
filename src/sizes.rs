//! Diagram element sizes in rails: node, relation label, frame paddings and title positions.
//! Reads size settings and spec texts; the layout works only with these numbers.

use crate::flows::{BoundMember, Extent};
use crate::slots::Axis;
use crate::content::{self, Block, ContentLayout, ContentSizes, node_text, text_width_of};
use crate::graph::DiagramGraph;
use crate::grid::GridArea;
use crate::settings::{GridSettings, SizeSettings, TagSettings};
use crate::spec::{DiagramSpec, SpecNode};
use crate::text::{self, NameFit};
use std::borrow::Cow;

/// Frame title: plate height, gap above the top node, inset from the frame edge, gap between
/// titles of nested frames, minimum top padding and bottom padding — in pixels.
const FRAME_TITLE_HEIGHT: f64 = text::FRAME_TITLE_HEIGHT;
const FRAME_TITLE_CLEARANCE: f64 = 4.0;
const FRAME_TITLE_INSET: f64 = text::FRAME_TITLE_INSET;
const FRAME_MIN_TOP_PAD: f64 = 22.0;
const FRAME_BOTTOM_PAD: f64 = 20.0;
/// Extra bottom padding per nesting level: bottoms of nested frames spread apart.
const FRAME_BOTTOM_STEP: f64 = 12.0;

/// Slot rectangle of a container: first and last row and column of its nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRect {
    pub first_row: i32,
    pub last_row: i32,
    pub first_column: i32,
    pub last_column: i32,
}

impl SlotRect {
    /// The first and the last line along an axis.
    pub fn span(&self, axis: Axis) -> (i32, i32) {
        axis.pick((self.first_column, self.last_column), (self.first_row, self.last_row))
    }

    pub fn set_span(&mut self, axis: Axis, (first, last): (i32, i32)) {
        match axis {
            Axis::Right => (self.first_column, self.last_column) = (first, last),
            Axis::Down => (self.first_row, self.last_row) = (first, last),
        }
    }

    /// The smallest rectangle around both.
    pub fn union(self, other: SlotRect) -> SlotRect {
        SlotRect {
            first_row: self.first_row.min(other.first_row),
            last_row: self.last_row.max(other.last_row),
            first_column: self.first_column.min(other.first_column),
            last_column: self.last_column.max(other.last_column),
        }
    }
}

/// Frame paddings around member nodes and its title position, in rails.
#[derive(Debug, Clone, Copy)]
pub struct FrameOffsets {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
    /// Title: offset from the frame's top-left corner and size.
    pub title_dx: f64,
    pub title_dy: f64,
    pub title_width: f64,
    pub title_height: f64,
}

/// Nodes whose text does not fit even the widest width, by what is wrong: a description cut to the lines the name
/// leaves, a name cut to two lines, a technology line wider than the node.
#[derive(Debug, Clone, Default)]
pub struct TooLong {
    pub descriptions: Vec<String>,
    pub names: Vec<String>,
    pub technologies: Vec<String>,
    /// A cell of the table is cut to its column.
    pub tables: Vec<String>,
    /// A child whose line does not stand whole in the widest node, by its node and its name: an error.
    pub children: Vec<(String, String)>,
    /// A tag whose plate is wider than the room of the widest node: an error.
    pub plates: Vec<String>,
    /// A node whose shape's padding leaves its texts no room in the common width, by its node and its type: an error.
    pub paddings: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct RailSizes {
    pub rail_pixels: f64,
    pub node_width_pixels: f64,
    pub node_width: i32,
    /// Rails of height of one slot: a plain node is this high. It is the slot of the model, or taller when enough
    /// nodes need a little more than that.
    pub node_height: i32,
    /// The height of one slot of the model before it grows, pixels: the room of a node's picture and of the texts
    /// beside it, whatever the slot.
    pub base_slot_pixels: f64,
    pub column_gap: i32,
    pub row_gap: i32,
    pub margin: i32,
    pub route_clearance: i32,
    pub frame_gap: f64,
    pub frame_clearance: f64,
    pub port_straight: i32,
    pub min_run: i32,
    pub label_clearance: f64,
    /// Frame paddings tried by compaction, from tight to normal; the last one is normal.
    pub frame_pad_variants_pixels: Vec<f64>,
    frame_pad_step_pixels: f64,
    /// Nodes whose text is cut or runs out of the node at the widest width.
    pub too_long: TooLong,
    /// Slots of height every node takes: 1 for a node of its texts alone, more when its content needs the room.
    pub node_span: Vec<i32>,
    /// Rails of height of every node's box: the node height for a node of its texts alone, the room its content
    /// needs otherwise. A tall box ends where its content ends; the rest of its span stays empty.
    pub node_box_height: Vec<i32>,
    /// The content of every node laid out in the common width: the tops of its blocks.
    pub node_content: Vec<ContentLayout>,
    /// The sizes of the children and of the plates of tags of a node.
    pub content: ContentSizes,
    /// What a name may do before the nodes widen: the rule the common width was found by, and the one the
    /// lines of every node are fitted by.
    pub name_fit: NameFit,
    /// The room of a cell of the grid around what it holds, pixels.
    pub cell_room: CellRoom,
    /// The title cells of a grid drawn as a table; None — no grid, or a grid drawn as frames.
    pub table: Option<TableSizes>,
    /// The wraps of every relation and fan label of the spec in rails, by the text and the technology, "" for none:
    /// they depend on the spec alone. Sorted by the texts.
    label_shapes: Vec<((String, String), Vec<text::EdgeLabelShape>)>,
    /// The nodes whose shape opens the middle port of each side alone, by node index; empty when none does.
    pub middle_ports: Vec<bool>,
    /// The paddings of the shapes of frames, by container id: top, right, bottom, left, pixels; empty when no frame
    /// has a shape with one.
    pub frame_paddings: Vec<(String, [f64; 4])>,
}

/// The room of a cell of the grid drawn as a frame around what it holds, pixels: its title near the top border and
/// a gap under the title, a bottom and a side room. A frame inside the cell adds its own padding.
#[derive(Debug, Clone, Copy)]
pub struct CellRoom {
    pub title_inset: f64,
    pub title_gap: f64,
    pub area_title_gap: f64,
    pub bottom: f64,
    pub side: f64,
}

/// A line of a title of a table is this many fonts high: the line box of a Gantt label.
pub const TITLE_LINE_BOX: f64 = 1.2;

/// The title of a row or a column of a table, as its title cell draws it.
#[derive(Debug, Clone)]
pub struct BandTitle {
    /// The text after the number plate, or the whole title: the label of the band, or its id without one.
    pub text: String,
    /// The digits of a leading step number, drawn on a plate before the text.
    pub step: Option<String>,
    /// The band has a type: its title starts with the type mark.
    pub typed: bool,
    /// The description under the title.
    pub description: Option<String>,
    /// The band has a picture: it stands left of the title and the description, as in the head of a node.
    pub pictured: bool,
}

/// The title cells of a table, pixels: the left strip of the row titles, the top strip of the column titles, the
/// fonts, and what every row and column needs of its extent for its title. Everything here is known before the
/// layout, so the strips are a fixed room of the slot layout, as the paddings of a frame are. A title cell is laid
/// out as the head of a node: the picture on the left, beside it the title — the type mark and the number plate
/// before its first line — and the description under the title.
#[derive(Debug, Clone)]
pub struct TableSizes {
    pub font: f64,
    /// From one line of a title to the next, and from the last line of a title to its description.
    pub line_step: f64,
    pub description_font: f64,
    /// From one line of a description to the next.
    pub description_step: f64,
    /// The side of the picture of a band: the picture of a node.
    pub picture: f64,
    pub padding: f64,
    /// The width of the separators, the borders of the strips and the outer border.
    pub separator: f64,
    /// The width of the strip of the row titles; 0 — a table of columns only.
    pub left_strip: f64,
    /// The height of the strip of the column titles: the tallest of them at the narrowest width of its column; 0 —
    /// a table of rows only.
    pub top_strip: f64,
    pub rows: Vec<BandTitle>,
    pub columns: Vec<BandTitle>,
    /// The height a row needs: its title cell at the width of the left strip.
    pub row_needs: Vec<f64>,
    /// The width a column needs: its longest word, a picture beside it counted.
    pub column_needs: Vec<f64>,
    /// The width of a column that holds no node: its title on one line, up to the limit of the left strip.
    pub column_alone: Vec<f64>,
    /// The title of every area of the map, laid out as one of a band: the room of its cell, width and height — on
    /// one line up to the limit of the left strip, as high as its lines.
    pub areas: Vec<(GridArea, BandTitle, [f64; 2])>,
}

impl TableSizes {
    /// The title cells of the grid of an expanded spec drawn as a table; None otherwise. `node_height` — the height
    /// of a node, whose picture a band takes.
    fn of(spec: &DiagramSpec, grid: &GridSettings, narrowest_column: f64, node_height: f64) -> Option<TableSizes> {
        let author = spec.grid.as_ref().filter(|author| crate::grid::drawing(author) == crate::grid::Drawing::Table)?;
        let title = |band: &crate::spec::SpecBand| {
            let label = band.label.clone().unwrap_or_else(|| band.id.clone());
            let (step, text) = match text::split_step(&label) {
                Some((step, rest)) => (Some(step.to_string()), rest.to_string()),
                None => (None, label),
            };
            BandTitle {
                text,
                step,
                // The picture of a title stands for the icon of its type: the title has one of the two.
                typed: band.band_type.is_some() && band.picture.is_none(),
                description: band.description.clone().filter(|description| !description.trim().is_empty()),
                pictured: band.picture.is_some(),
            }
        };
        let mut table = TableSizes {
            font: grid.title_font_pixels,
            line_step: grid.title_font_pixels + grid.title_line_gap_pixels,
            description_font: grid.description_font_pixels,
            description_step: grid.description_font_pixels + grid.description_line_gap_pixels,
            picture: text::picture_side(node_height),
            padding: grid.title_padding_pixels,
            separator: grid.separator_pixels,
            left_strip: 0.0,
            top_strip: 0.0,
            rows: author.rows.iter().map(title).collect(),
            columns: author.columns.iter().map(title).collect(),
            row_needs: Vec::new(),
            column_needs: Vec::new(),
            column_alone: Vec::new(),
            areas: Vec::new(),
        };
        let limit = grid.title_column_max_pixels;
        // A title too wide for the limit wraps; one whose longest word does not fit the limit keeps that word whole.
        table.left_strip =
            table.rows.iter().map(|title| table.one_line_width(title).min(limit.max(table.least_width(title)))).fold(0.0, f64::max);
        table.row_needs = table.rows.iter().map(|title| table.height(title, table.left_strip)).collect();
        table.column_needs = table.columns.iter().map(|title| table.least_width(title)).collect();
        table.column_alone =
            table.columns.iter().zip(&table.column_needs).map(|(title, &least)| table.one_line_width(title).min(limit.max(least))).collect();
        // An area has a title unless its item sets an empty label. The title of an area that holds no node adds its
        // room, with the insets it stands at, to the bands it covers, shared among them.
        let areas: Vec<_> = crate::grid::map_areas(author)
            .into_iter()
            .filter_map(|(id, area)| {
                let item = Some(crate::grid::area_item(author, &id)).filter(|item| item.label.as_deref() != Some(""))?;
                let title = title(&item);
                let width = table.one_line_width(&title).min(limit.max(table.least_width(&title)));
                let height = table.height(&title, width);
                Some((area, title, [width, height]))
            })
            .collect();
        for (area, _, [width, height]) in areas.iter().filter(|(area, ..)| spec.containers.iter().all(|container| container.area != Some(*area))) {
            let (height, width) = (height + grid.title_inset_pixels, width + FRAME_TITLE_INSET);
            for (span, needs, room) in [(area.row, &mut table.row_needs, height), (area.column, &mut table.column_needs, width)] {
                if let Some(span) = span {
                    let share = room / (span.last - span.first + 1) as f64;
                    needs.iter_mut().skip(span.first).take(span.last - span.first + 1).for_each(|need| *need = need.max(share));
                }
            }
        }
        table.areas = areas;
        let held: Vec<usize> =
            spec.containers.iter().filter_map(|container| container.area.and_then(|area| area.column)).flat_map(|span| span.first..=span.last).collect();
        table.top_strip = (0..table.columns.len())
            .map(|column| {
                let width = match held.contains(&column) {
                    true => narrowest_column.max(table.column_needs[column]),
                    false => table.column_alone[column],
                };
                table.height(&table.columns[column], width)
            })
            .fold(0.0, f64::max);
        Some(table)
    }

    /// The title of an area of the map and the room of its cell, pixels; None for an area the map does not name and
    /// for an area without a title.
    pub fn area(&self, area: GridArea) -> Option<(&BandTitle, [f64; 2])> {
        self.areas.iter().find(|(named, ..)| *named == area).map(|(_, title, room)| (title, *room))
    }

    /// What stands before the text on the first line: the type mark and the number plate.
    pub fn indent(&self, title: &BandTitle) -> f64 {
        let mark = if title.typed { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 };
        let plate = title.step.as_deref().map_or(0.0, |step| {
            text::step_plate_width(step) + if title.text.is_empty() { 0.0 } else { text::STEP_BADGE_TEXT_GAP }
        });
        mark + plate
    }

    /// What the picture takes of the width of a title cell, left of the text: the picture and the pad after it, as
    /// in a node; 0 without a picture.
    pub fn beside(&self, title: &BandTitle) -> f64 {
        if title.pictured { self.picture + text::NODE_PICTURE_PAD } else { 0.0 }
    }

    /// The width of the text of a title cell this wide: its paddings and the picture left out.
    pub fn text_width(&self, title: &BandTitle, width: f64) -> f64 {
        width - 2.0 * self.padding - self.beside(title)
    }

    /// The lines of a title in a title cell this wide.
    pub fn lines(&self, title: &BandTitle, width: f64) -> Vec<String> {
        text::wrap_words_indented(&title.text, self.text_width(title, width), self.indent(title), self.font)
    }

    /// The lines of the description of a title cell this wide; none without a description.
    pub fn description_lines(&self, title: &BandTitle, width: f64) -> Vec<String> {
        title.description.as_deref().map_or(Vec::new(), |description| {
            text::wrap_words(description, self.text_width(title, width), self.description_font)
        })
    }

    /// The height of the lines of a title, its paddings left out; a title of a plate alone is one line high.
    pub fn text_height(&self, lines: usize) -> f64 {
        self.font * TITLE_LINE_BOX + lines.saturating_sub(1) as f64 * self.line_step
    }

    /// The height of the lines of a description, from the last line of its title; 0 without one.
    pub fn description_height(&self, lines: usize) -> f64 {
        match lines {
            0 => 0.0,
            count => self.line_step - self.font + self.description_font * TITLE_LINE_BOX + (count - 1) as f64 * self.description_step,
        }
    }

    /// The height of a title cell this wide: its title and its description, or its picture when that is higher, and
    /// its paddings.
    pub fn height(&self, title: &BandTitle, width: f64) -> f64 {
        let text = self.text_height(self.lines(title, width).len()) + self.description_height(self.description_lines(title, width).len());
        let picture = if title.pictured { self.picture } else { 0.0 };
        text.max(picture) + 2.0 * self.padding
    }

    /// The width of a title cell that holds its title and its description each on one line.
    pub fn one_line_width(&self, title: &BandTitle) -> f64 {
        let description = title.description.as_deref().map_or(0.0, |description| text::text_width(description, self.description_font));
        self.beside(title) + (self.indent(title) + text::text_width(&title.text, self.font)).max(description) + 2.0 * self.padding
    }

    /// The narrowest title cell that cuts no word: its longest word — the first one after the mark and the plate —,
    /// of the title or of the description, the picture beside them.
    pub fn least_width(&self, title: &BandTitle) -> f64 {
        let words = title.text.split_whitespace().enumerate();
        let widest = words
            .map(|(place, word)| text::text_width(word, self.font) + if place == 0 { self.indent(title) } else { 0.0 })
            .fold(self.indent(title), f64::max);
        let described = title.description.as_deref().unwrap_or("").split_whitespace();
        let widest = described.map(|word| text::text_width(word, self.description_font)).fold(widest, f64::max);
        self.beside(title) + widest + 2.0 * self.padding
    }
}

impl RailSizes {
    pub fn new(spec: &DiagramSpec, settings: &SizeSettings, tags: &TagSettings, grid: &GridSettings) -> RailSizes {
        RailSizes::with_names(spec, settings, tags, grid, text::NAME_ON_ONE_LINE)
    }

    /// The sizes of a diagram whose names follow a rule of their own: what a name may do before the nodes widen.
    pub fn with_names(
        spec: &DiagramSpec,
        settings: &SizeSettings,
        tags: &TagSettings,
        grid: &GridSettings,
        name_fit: NameFit,
    ) -> RailSizes {
        let rail = settings.rail_pixels;
        let node_height_pixels = (settings.node_height_pixels / (SLOT_STEP_RAILS * rail)).ceil() * SLOT_STEP_RAILS * rail;
        let sizes = ContentSizes::of(settings, tags);
        let children = sizes.children;
        let blocks: Vec<Vec<Box<dyn Block + '_>>> =
            spec.nodes.iter().map(|node| content::node_blocks(node, &spec.tags, node_height_pixels, name_fit, sizes)).collect();
        let (node_width_pixels, mut too_long) =
            common_node_width_pixels(spec, &blocks, settings, node_height_pixels, name_fit);
        for node in &spec.nodes {
            if !node.table.is_empty() {
                if node_table_layout(node, node_width_pixels, node_height_pixels, name_fit).cut {
                    too_long.tables.push(node.id.clone());
                }
            }
            if let Some(child) = node.children.iter().find(|child| !children.fits(child, node_width_pixels)) {
                too_long.children.push((node.id.clone(), child.name.clone()));
            }
            let room = content::tag_room(node_width_pixels, content::tag_insets(node, node_height_pixels));
            for (_, tag) in content::node_tags(node, &spec.tags) {
                if sizes.tags.plate_width(tag) > room && !too_long.plates.contains(&tag.id) {
                    too_long.plates.push(tag.id.clone());
                }
            }
        }
        // A padding leaves the texts of a node of its shape some room: past both insets of the icons of a node.
        for node in spec.nodes.iter().filter(|node| node.shape.as_ref().is_some_and(|shape| !shape.text.is_figure())) {
            let padding = node.shape.as_ref().map_or(0.0, |shape| shape.padding[1] + shape.padding[3]);
            if node_width_pixels - padding <= 2.0 * text::NODE_ICON_INSET {
                too_long.paddings.push((node.id.clone(), node.node_type.clone()));
            }
        }
        // A figure's name stands beside it, in the room the figure leaves of the common width.
        for node in spec.nodes.iter().filter(|node| node.shape.as_ref().is_some_and(|shape| shape.text == crate::shapes::TextPlace::Beside)) {
            let figure = settings.figure_size_pixels.min(node_width_pixels).min(node_height_pixels);
            if text::figure_lines(&node.name, (node_width_pixels - figure) / 2.0).name_cut && !too_long.names.contains(&node.id) {
                too_long.names.push(node.id.clone());
            }
        }
        let gap = settings.row_gap_rails as f64 * rail;
        // Every node in a slot this high: its content laid out in the common width.
        let lay_out = |slot: f64| -> Vec<ContentLayout> {
            let node_height = (slot / rail).round() as i32;
            blocks
                .iter()
                .zip(&spec.nodes)
                .map(|(blocks, node)| {
                    let padding = node.shape.as_ref().filter(|shape| !shape.text.is_figure()).map_or([0.0; 2], |shape| [shape.padding[0], shape.padding[2]]);
                    content::padded_layout(blocks, node_width_pixels, slot, gap, rail, node_height, settings, padding)
                })
                .collect()
        };
        let base = lay_out(node_height_pixels);
        let slot = grown_slot(&base, node_height_pixels, SLOT_STEP_RAILS * rail, settings);
        let node_content = match slot == node_height_pixels {
            true => base,
            false => lay_out(slot),
        };
        let node_height = (slot / rail).round() as i32;
        let node_span = node_content.iter().map(|content| content.span).collect();
        let node_box_height = node_content.iter().map(|content| content.box_height).collect();
        let mut frame_pad_variants_pixels = settings.frame_pad_variants_pixels.clone();
        frame_pad_variants_pixels.push(settings.frame_pad_step_pixels);
        let texts = |label: &Option<String>, technology: &Option<String>| {
            (label.clone().unwrap_or_default(), technology.clone().unwrap_or_default())
        };
        let mut labels: Vec<(String, String)> = spec.relations.iter().map(|relation| texts(&relation.label, &relation.technology))
            .chain(spec.fans.iter().map(|fan| texts(&fan.label, &fan.technology)))
            .collect();
        labels.sort_unstable();
        labels.dedup();
        let label_shapes = labels
            .into_iter()
            .map(|(label, technology)| {
                let shapes = wrap_label(Some(&label), Some(&technology), rail);
                ((label, technology), shapes)
            })
            .collect();
        RailSizes {
            rail_pixels: rail,
            node_width_pixels,
            node_width: (node_width_pixels / rail).round() as i32,
            node_height,
            base_slot_pixels: node_height_pixels,
            column_gap: settings.column_gap_rails,
            row_gap: settings.row_gap_rails,
            margin: settings.margin_rails,
            route_clearance: settings.route_clearance_rails,
            frame_gap: settings.frame_gap_rails,
            frame_clearance: settings.frame_clearance_pixels / rail,
            port_straight: settings.port_straight_rails,
            min_run: settings.min_run_rails,
            label_clearance: settings.label_clearance_pixels / rail,
            frame_pad_variants_pixels,
            frame_pad_step_pixels: settings.frame_pad_step_pixels,
            too_long,
            node_span,
            node_box_height,
            node_content,
            content: sizes,
            name_fit,
            cell_room: CellRoom {
                title_inset: grid.title_inset_pixels,
                title_gap: grid.title_gap_pixels,
                area_title_gap: grid.area_title_gap_pixels,
                bottom: grid.bottom_pixels,
                side: grid.side_pixels,
            },
            table: TableSizes::of(spec, grid, node_width_pixels + 2.0 * grid.side_pixels, node_height_pixels),
            label_shapes,
            frame_paddings: spec
                .containers
                .iter()
                .filter_map(|container| Some((container.id.clone(), container.shape.as_ref()?.padding)))
                .filter(|(_, padding)| *padding != [0.0; 4])
                .collect(),
            middle_ports: match spec.nodes.iter().any(|node| node.shape.as_ref().is_some_and(crate::shapes::Shape::middle_ports)) {
                true => spec.nodes.iter().map(|node| node.shape.as_ref().is_some_and(crate::shapes::Shape::middle_ports)).collect(),
                false => Vec::new(),
            },
        }
    }

    /// Slots of height a node takes, from its top slot down.
    pub fn span_of(&self, node: usize) -> i32 {
        self.node_span.get(node).copied().unwrap_or(1)
    }

    /// Rails of height of a node's box, from its top.
    pub fn box_height_of(&self, node: usize) -> i32 {
        self.node_box_height.get(node).copied().unwrap_or(self.node_height)
    }

    /// Relation label variants on one, two and three lines; plate size in rails. A label of the spec is wrapped once.
    pub fn edge_label_shapes(&self, label: Option<&str>, technology: Option<&str>) -> Cow<'_, [text::EdgeLabelShape]> {
        let key = (label.unwrap_or(""), technology.unwrap_or(""));
        match self.label_shapes.binary_search_by(|((label, technology), _)| (label.as_str(), technology.as_str()).cmp(&key)) {
            Ok(found) => Cow::Borrowed(&self.label_shapes[found].1),
            Err(_) => Cow::Owned(wrap_label(label, technology, self.rail_pixels)),
        }
    }

    /// Frame paddings: left, right and top — step × nesting height, top at least the room for the title;
    /// bottom 20 px plus a bottom step per nesting level, so bottoms of nested frames do not merge.
    /// The frame title always sits in its top-left corner, whatever is inside.
    /// A cell of the grid has paddings by what it holds instead (`cell_offsets`). The cells of a band of the grid
    /// share the band's paddings along its axis, the largest of theirs: the cells of a row one top and one bottom
    /// padding, of a column one left and one right, so their borders lie on one line even when one of them holds a
    /// nested frame.
    /// rects — the bound slot rectangles by container; empty — every nested frame counts on every side.
    /// pad_step_pixels — padding step; None — the default step from settings.
    pub fn frame_offsets(
        &self,
        graph: &DiagramGraph,
        rects: &[SlotRect],
        pad_step_pixels: Option<f64>,
    ) -> Vec<FrameOffsets> {
        let mut offsets: Vec<FrameOffsets> = graph
            .containers
            .iter()
            .map(|container| self.frame_offsets_of(container.nesting_height, &container.label, container.typed, pad_step_pixels))
            .collect();
        // A shaped frame keeps the room of its shape's padding inside its own; its title stands in that room.
        for (id, [top, right, bottom, left]) in &self.frame_paddings {
            if let Some(container) = graph.containers.iter().position(|container| &container.id == id && container.area.is_none()) {
                let rail = self.rail_pixels;
                let offsets = &mut offsets[container];
                (offsets.top, offsets.right, offsets.bottom, offsets.left) =
                    (offsets.top + top / rail, offsets.right + right / rail, offsets.bottom + bottom / rail, offsets.left + left / rail);
                (offsets.title_dy, offsets.title_dx) = (offsets.title_dy + top / rail, offsets.title_dx + left / rail);
            }
        }
        // A cell holds frames of the author, never another cell: their paddings are known by now.
        for cell in (0..graph.containers.len()).filter(|&container| graph.containers[container].area.is_some()) {
            offsets[cell] = self.cell_offsets(graph, cell, rects, &offsets);
        }
        // The side of the paddings along an axis: its start or its end.
        fn padding(offsets: &mut FrameOffsets, axis: Axis, end: bool) -> &mut f64 {
            match (axis, end) {
                (Axis::Down, false) => &mut offsets.top,
                (Axis::Down, true) => &mut offsets.bottom,
                (Axis::Right, false) => &mut offsets.left,
                (Axis::Right, true) => &mut offsets.right,
            }
        }
        for binding in graph.grid_bindings.iter().filter(|binding| binding.extent == Extent::Full) {
            let axis = binding.axis;
            // At every line, the outer two too, the cells that end before it share the largest end padding and
            // those that start at it the largest start padding.
            let share = |offsets: &mut [FrameOffsets]| {
                for line in 0..=binding.count {
                    for end in [true, false] {
                        let largest = binding.side(line, end).map(|cell| *padding(&mut offsets[cell], axis, end)).fold(0.0, f64::max);
                        for cell in binding.side(line, end) {
                            *padding(&mut offsets[cell], axis, end) = largest;
                        }
                    }
                }
            };
            share(&mut offsets);
            // A band of a table whose title needs more than the band has grows by the difference, half at each
            // border, so what it holds stays in its middle: the content of a band is at least one slot along the
            // axis. The cells that start and end in the band meet its need; a run of bands that no other cell starts
            // or ends in is met by the cells over all of it, with the sum of the needs. A side the grid does not
            // describe has no titles.
            let Some(table) = &self.table else { continue };
            let inside = |member: &BoundMember, line: usize| member.first < line && line <= member.last;
            for member in binding.members.iter().filter(|member| {
                binding.members.iter().all(|other| !inside(member, other.first) && !inside(member, other.last + 1))
            }) {
                let area = graph.containers[member.container].area.expect("a member of the grid is an area");
                let (span, needs, content) = match axis {
                    Axis::Down => (area.row, &table.row_needs, self.node_height as f64),
                    Axis::Right => (area.column, &table.column_needs, self.node_width as f64),
                };
                let Some(span) = span.filter(|_| !needs.is_empty()) else { continue };
                let need: f64 = needs[span.first..=span.last].iter().sum();
                let cell = &mut offsets[member.container];
                let (low, high) = match axis {
                    Axis::Down => (&mut cell.top, &mut cell.bottom),
                    Axis::Right => (&mut cell.left, &mut cell.right),
                };
                let growth = (need / self.rail_pixels - content - *low - *high).max(0.0);
                *low += growth / 2.0;
                *high += growth / 2.0;
            }
            // A cell over a run grows apart from the cells beside it: they share its paddings again.
            share(&mut offsets);
        }
        offsets
    }

    /// Paddings and title of a cell of the grid: its own room beyond what it holds. On each side, beyond a frame
    /// inside it that reaches that side — its padding included —, or beyond its nodes: on top the title near the
    /// border and the gap under it, at the bottom and at the sides the room of the grid. `offsets` — the paddings
    /// of the frames inside it.
    fn cell_offsets(&self, graph: &DiagramGraph, cell: usize, rects: &[SlotRect], offsets: &[FrameOffsets]) -> FrameOffsets {
        let rail = self.rail_pixels;
        let room = &self.cell_room;
        let container = &graph.containers[cell];
        // The largest padding of the frames inside that reach a side of the cell: the slot line of the side is theirs.
        let nested = |line: fn(&SlotRect) -> i32, padding: fn(&FrameOffsets) -> f64| {
            container
                .children
                .iter()
                .filter(|&&child| match (rects.get(cell), rects.get(child)) {
                    (Some(outer), Some(inner)) => line(outer) == line(inner),
                    _ => true,
                })
                .map(|&child| padding(&offsets[child]))
                .fold(0.0, f64::max)
        };
        // A plain cell of a table has no title: the table draws it in its strip. An area of a table has the title
        // of a lane unless its label is empty, as high as its cell when it is laid out as one of a band.
        let cell = container.area.and_then(|area| self.table.as_ref()?.area(area)).map(|(_, size)| size);
        let titled = self.table.is_none() || cell.is_some();
        let title = match titled {
            true => match cell {
                Some([_, height]) => room.title_inset + height + room.area_title_gap,
                None => room.title_inset + FRAME_TITLE_HEIGHT + room.title_gap,
            },
            false => room.bottom,
        };
        let offsets = match titled {
            true => self.lane_offsets(&container.label, container.typed),
            false => self.band_offsets(&container.label, container.typed),
        };
        FrameOffsets {
            left: room.side / rail + nested(|rect| rect.first_column, |offsets| offsets.left),
            right: room.side / rail + nested(|rect| rect.last_column, |offsets| offsets.right),
            top: title / rail + nested(|rect| rect.first_row, |offsets| offsets.top),
            bottom: room.bottom / rail + nested(|rect| rect.last_row, |offsets| offsets.bottom),
            ..cell.map_or(offsets, |[width, height]| FrameOffsets { title_width: width / rail, title_height: height / rail, ..offsets })
        }
    }

    /// Whether the title of a band of the grid — a cell or an empty band — draws its step number on a plate.
    pub fn band_step_badge(&self, label: &str) -> bool {
        text::step_number(label).is_some()
    }

    /// Paddings and title of a frame of a band of the grid: those of a frame with no frame inside, the title at
    /// the inset of the grid below the border — so the titles of neighbouring bands, an empty one among them, stand
    /// on one line — and measured with its number plate. A band of a table has no title of its own: the table
    /// draws it in its strip.
    pub fn band_offsets(&self, label: &str, typed: bool) -> FrameOffsets {
        let offsets = self.lane_offsets(label, typed);
        match self.table {
            Some(_) => FrameOffsets { title_dx: 0.0, title_dy: 0.0, title_width: 0.0, title_height: 0.0, ..offsets },
            None => offsets,
        }
    }

    /// Paddings and title of a lane, the frame of a band of the grid drawn as frames: the title at the inset of the
    /// grid below the border, measured with its number plate. An area of a table has the same title.
    fn lane_offsets(&self, label: &str, typed: bool) -> FrameOffsets {
        FrameOffsets {
            title_dy: self.cell_room.title_inset / self.rail_pixels,
            title_width: title_width(label, typed, self.band_step_badge(label)) / self.rail_pixels,
            ..self.frame_offsets_of(1, label, typed, None)
        }
    }

    /// Paddings and title of one frame by its nesting height — 1 with no frame inside — its title and whether it
    /// has a type. pad_step_pixels — padding step; None — the default step from settings.
    pub fn frame_offsets_of(&self, nesting_height: usize, label: &str, typed: bool, pad_step_pixels: Option<f64>) -> FrameOffsets {
        let rail = self.rail_pixels;
        let pad_step = pad_step_pixels.unwrap_or(self.frame_pad_step_pixels);
        let depth = nesting_height as f64;
        let pad = pad_step * depth;
        let top = pad
            .max(FRAME_MIN_TOP_PAD)
            .max(FRAME_TITLE_INSET + FRAME_TITLE_HEIGHT + FRAME_TITLE_CLEARANCE);
        FrameOffsets {
            left: pad / rail,
            right: pad / rail,
            top: top / rail,
            bottom: (FRAME_BOTTOM_PAD + FRAME_BOTTOM_STEP * (depth - 1.0)) / rail,
            title_dx: FRAME_TITLE_INSET / rail,
            title_dy: FRAME_TITLE_INSET / rail,
            title_width: title_width(label, typed, false) / rail,
            title_height: FRAME_TITLE_HEIGHT / rail,
        }
    }
}

/// The width of a frame title, pixels: the type icon of a typed frame and the title plate, the step number on its
/// own plate with `step_badge`.
fn title_width(label: &str, typed: bool, step_badge: bool) -> f64 {
    text::frame_title_width(label, step_badge) + if typed { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 }
}

/// A slot is a whole number of these rails high and grows by as many: the centre line of a node stays on a rail.
const SLOT_STEP_RAILS: f64 = 2.0;

/// The height of the slot of a diagram, pixels: the slot of the model `base`, or taller by the fewest steps `step`
/// that hold every node that needs a little more — no more than `slot_growth_steps_max` steps — when such nodes are
/// at least the share `slot_growth_share` of all nodes. `contents` — every node laid out in the slot of the model.
fn grown_slot(contents: &[ContentLayout], base: f64, step: f64, settings: &SizeSettings) -> f64 {
    let steps: Vec<i32> = contents
        .iter()
        .filter(|content| !content.plain() && content.height > base)
        .map(|content| ((content.height - base) / step).ceil() as i32)
        .filter(|&steps| steps <= settings.slot_growth_steps_max)
        .collect();
    match steps.iter().max() {
        Some(&most) if steps.len() as f64 >= settings.slot_growth_share * contents.len() as f64 => base + most as f64 * step,
        _ => base,
    }
}

/// Table of a node in a node this wide, with one slot of this height: its columns, its cut cells and the height
/// the node needs.
pub fn node_table_layout(node: &SpecNode, node_width: f64, node_height: f64, name_fit: NameFit) -> text::TableLayout {
    let lines = text::node_lines(&node_text(node), text_width_of(node, node_width, node_height), name_fit);
    text::table_layout(&node.table, &lines, node.picture.is_some(), node_width, node_height)
}

/// Common node width: the smallest multiple of two rails at which every block of every node fits — the name as
/// `name_fit` lets it stand, on one line at its preferred font in most diagrams, the description on the lines the
/// name leaves, three under a name of one line, the table with every cell whole; the text of a node with a picture has the
/// width left beside the picture. A diagram with a node of more than its texts may grow wider than one without.
/// Returns the width and, at the widest one, the nodes whose text is cut.
fn common_node_width_pixels(
    spec: &DiagramSpec,
    blocks: &[Vec<Box<dyn Block + '_>>],
    settings: &SizeSettings,
    node_height: f64,
    name_fit: NameFit,
) -> (f64, TooLong) {
    let text_width = |node: &SpecNode, width: f64| text_width_of(node, width, node_height);
    let step = settings.rail_pixels * 2.0;
    let widest = if blocks.iter().any(|node| !content::is_plain(node)) {
        settings.node_width_max_table_pixels
    } else {
        settings.node_width_max_pixels
    };
    let min = settings.node_width_min_pixels;
    if let Some(width) = content::common_width(blocks, min, widest, step) {
        return (width, TooLong::default());
    }
    let width = content::widest_width(min, widest, step);
    let mut too_long = TooLong::default();
    for node in &spec.nodes {
        let (text, room) = (node_text(node), text_width(node, width));
        let lines = text::node_lines(&text, room, name_fit);
        if lines.description_cut {
            too_long.descriptions.push(node.id.clone());
        }
        if lines.name_cut {
            too_long.names.push(node.id.clone());
        }
        if !text::technology_fits(&text, room) {
            too_long.technologies.push(node.id.clone());
        }
    }
    (width, too_long)
}

/// Slot rectangle of a container from its nodes' slots; the graph has no empty container.
pub fn container_slot_rect(graph: &DiagramGraph, container: usize, row: &[i32], column: &[i32]) -> SlotRect {
    let nodes = graph.containers[container].all_nodes.iter().copied();
    crate::flows::bounding(nodes, row, column).expect("a container holds nodes")
}

/// Relation label variants on one, two and three lines; plate size in rails. No text is the same as an empty one.
fn wrap_label(label: Option<&str>, technology: Option<&str>, rail: f64) -> Vec<text::EdgeLabelShape> {
    text::edge_label_shapes(label, technology, true, text::EDGE_LABEL_FONT, text::EDGE_LABEL_MAX_LINES)
        .into_iter()
        .map(|shape| text::EdgeLabelShape { width: shape.width / rail, height: shape.height / rail, ..shape })
        .collect()
}

/// The grid keeps two parallel lines of different relations at least one rail apart: a rail holds one line.
pub(crate) const LINE_GAP_RAILS: f64 = 1.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::spec::tests::spec_from_json;

    /// A spec of `plain` plain nodes and `tagged` nodes whose tag makes them a little taller than one slot.
    fn spec(plain: usize, tagged: usize) -> DiagramSpec {
        let mut nodes: Vec<String> = (0..plain).map(|index| format!(r#"{{"id":"p{index}","name":"Dock {index}"}}"#)).collect();
        nodes.extend((0..tagged).map(|index| {
            format!(r#"{{"id":"t{index}","name":"Quay {index}","description":"berths ships","technology":"Rust","tags":["pub"]}}"#)
        }));
        spec_from_json(&format!(r#"{{"tags":[{{"id":"pub","label":"public"}}],"nodes":[{}]}}"#, nodes.join(",")))
    }

    /// Every shape of the catalogue keeps a standard node — a name and a line of description, the icon of its type —
    /// in one slot, and so keeps its slots: a padding adds rows only to a node that needs them; a padding that does
    /// not hold the texts in the slot adds a row, as a table does.
    #[test]
    fn a_shape_keeps_a_standard_node_in_one_slot() {
        let settings = Settings::load(None).unwrap();
        for name in crate::shapes::shape_names() {
            let mut spec = spec_from_json(r#"{"nodes":[{"id":"a","name":"Parcel registry","description":"Every parcel and its way"}]}"#);
            spec.nodes[0].shape = crate::shapes::shape(name).cloned();
            let sizes = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
            assert_eq!(sizes.node_span, [1], "{name}");
        }
        let mut spec = spec_from_json(r#"{"nodes":[{"id":"a","name":"Parcel registry","description":"Every parcel and its way"}]}"#);
        spec.nodes[0].shape = crate::shapes::resolve(None, Some(&serde_json::json!([40, 0, 40, 0])), None).unwrap();
        assert_eq!(RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid).node_span, [2]);
    }

    /// The slot grows by one step when nodes a little taller than it are common, and every node stands in one slot
    /// of it; when they are rare, they span two slots of the model. A share above 1 and no steps never grow it, and
    /// neither does a sequence.
    #[test]
    fn the_slot_grows_when_nodes_a_little_taller_are_common() {
        let settings = Settings::load(None).unwrap();
        let sizes = &settings.sizes;
        let base = (sizes.node_height_pixels / sizes.rail_pixels).round() as i32;
        let step = SLOT_STEP_RAILS as i32;
        let common = RailSizes::new(&spec(2, 1), sizes, &settings.tags, &settings.grid);
        assert!(common.node_content[2].height > common.base_slot_pixels, "the tagged node needs more than a slot");
        assert_eq!(common.node_height, base + step);
        assert_eq!(common.base_slot_pixels, sizes.node_height_pixels);
        assert_eq!(common.node_span, [1, 1, 1]);
        assert_eq!(common.node_box_height, [base + step; 3]);
        let rare = RailSizes::new(&spec(7, 1), sizes, &settings.tags, &settings.grid);
        assert_eq!(rare.node_height, base);
        assert_eq!(rare.node_span[7], 2);
        assert_eq!(&rare.node_span[..7], [1; 7]);
        for (share, steps) in [(1.01, 1), (0.33, 0)] {
            let never = SizeSettings { slot_growth_share: share, slot_growth_steps_max: steps, ..sizes.clone() };
            let sizes = RailSizes::new(&spec(0, 3), &never, &settings.tags, &settings.grid);
            assert_eq!((sizes.node_height, sizes.node_span.clone()), (base, vec![2; 3]), "share {share}, {steps} steps");
        }
        let sequence = crate::kinds::sequence::sequence_sizes(&spec(0, 3), &settings);
        assert_eq!(sequence.node_height, base);
    }
}
