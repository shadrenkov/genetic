//! The content of a node: a stack of blocks — its texts, then whatever it holds under them. The rule here knows a
//! block only by what it declares: whether it fits a width, how high it is in a width, and the edge it stands
//! against. From that alone it finds the common width of a diagram, and per node the top of every block, the
//! height the content needs, the slots the node spans and the rails of its box. A new kind of content is a new
//! block; the rule stays as it is.

use crate::settings::{SizeSettings, TagSettings};
use crate::spec::{SpecChild, SpecNode, SpecTag};
use crate::text::{self, NameFit, NodeText};

/// The edge of a node a block stands against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Under the block before it, from the top of the node down.
    Top,
    /// Over the block after it, from the bottom of the box up.
    Bottom,
}

/// A part of a node's content.
pub trait Block {
    /// Whether the block is drawn whole in a node this wide: its narrowest width, as a test.
    fn fits(&self, width: f64) -> bool;
    /// Its height in pixels in a node this wide.
    fn height(&self, width: f64) -> f64;
    /// The edge of the node it stands against: the top, but for a block that stands at the foot.
    fn anchor(&self) -> Anchor {
        Anchor::Top
    }
    /// Whether a node of this block alone is a plain node: one slot, the block centred in it, as a node of its texts
    /// alone has always been. A block of more than the texts is not.
    fn plain(&self) -> bool {
        false
    }
}

/// Whether a node of these blocks is a plain node: its texts alone.
pub fn is_plain(blocks: &[Box<dyn Block + '_>]) -> bool {
    match blocks {
        [] => true,
        [block] => block.plain(),
        _ => false,
    }
}

/// The content of one node laid out in one width.
#[derive(Debug, Clone, PartialEq)]
pub struct ContentLayout {
    /// The top of every block from the top of the node, pixels, in the order of the blocks.
    pub tops: Vec<f64>,
    /// The height the content needs, pixels: the blocks, the gaps between them and the room under the last.
    pub height: f64,
    /// Slots of height the node takes.
    pub span: i32,
    /// Rails of height of the node's box.
    pub box_height: i32,
    /// The height of every block, pixels, and the edge it stands against: what places the blocks in a node.
    pub heights: Vec<f64>,
    pub anchors: Vec<Anchor>,
    /// A plain node: its texts alone in one slot.
    plain: bool,
    /// The first block is centred in the room the bottom blocks leave it in a node of one slot; otherwise it keeps
    /// to the top.
    centred: bool,
    /// The gap between two blocks, the room under the last and the height of the box, pixels, the rule used.
    gap: f64,
    bottom: f64,
    box_pixels: f64,
    /// The room a shape's padding keeps above the first block, pixels: the blocks stand under it.
    top: f64,
}

impl ContentLayout {
    /// A node of its texts alone: one slot, its texts centred, as a node without content has always been.
    pub fn plain(&self) -> bool {
        self.plain
    }

    /// The same layout with the first block kept to the top of the node in one slot too: for a row of boxes whose
    /// tops stand on one line, where the first lines of the boxes read best on one line as well.
    pub fn first_at_top(self) -> ContentLayout {
        ContentLayout { centred: false, ..self }
    }

    /// The same layout in a box at least `box_height` rails high: the box grows, the top blocks keep their tops and
    /// the bottom blocks stand on its new bottom. For a row of boxes that stand their bottom blocks on one line.
    pub fn stretched(self, box_height: i32) -> ContentLayout {
        if box_height <= self.box_height {
            return self;
        }
        let box_pixels = self.box_pixels / self.box_height as f64 * box_height as f64;
        let tops = stack(self.top, &self.heights, &self.anchors, box_pixels - self.top, [self.gap, self.bottom]);
        ContentLayout { tops, box_height, box_pixels, ..self }
    }

    /// The top of every block of a node whose top is at `origin`, pixels: `tops` moved there, summed from the
    /// origin in the order of the rule, so a top is the same number however far down the node stands.
    pub fn tops_from(&self, origin: f64) -> Vec<f64> {
        stack(origin + self.top, &self.heights, &self.anchors, self.box_pixels - self.top, [self.gap, self.bottom])
    }

    /// The height of the room the first block stands in, from the top of the node, pixels. In a node of one slot
    /// whose other blocks all stand on the bottom, it is everything above them, less the gap: the first block is
    /// centred there, as the texts of a plain node are centred in their slot, unless `first_at_top` kept it to the
    /// top. Otherwise it is the first block's own height, at the top of the node. A block alone in a node that is
    /// not plain has the whole box above the bottom room.
    pub fn head_room(&self) -> f64 {
        let on_bottom = self.anchors.len() > 1 && self.anchors[1..].iter().all(|anchor| *anchor == Anchor::Bottom);
        match (self.span, on_bottom) {
            (1, true) if self.centred => self.tops[1] - self.gap - self.top,
            _ if self.anchors.len() == 1 && !self.plain => self.box_pixels - self.bottom - self.tops[0],
            _ => self.heights.first().copied().unwrap_or(0.0),
        }
    }
}

/// The tops of blocks of these heights and anchors in a node whose top is at `origin` and whose box is `box_height`
/// pixels high: top blocks run down from the origin, one gap after each; bottom blocks run up from the bottom room.
/// `room` — the gap between two blocks and the room under the last.
fn stack(origin: f64, heights: &[f64], anchors: &[Anchor], box_height: f64, [gap, bottom]: [f64; 2]) -> Vec<f64> {
    let mut tops = vec![origin; heights.len()];
    let mut down = origin;
    for (index, anchor) in anchors.iter().enumerate() {
        if *anchor == Anchor::Top {
            tops[index] = down;
            down = down + heights[index] + gap;
        }
    }
    let mut up = origin + box_height - bottom;
    for (index, anchor) in anchors.iter().enumerate().rev() {
        if *anchor == Anchor::Bottom {
            tops[index] = up - heights[index];
            up = tops[index] - gap;
        }
    }
    tops
}

/// The content of a node in a node this wide. `slot` is the height of one slot and `gap_rows` the corridor between
/// two slots, pixels; `rail` is the pixels of a rail and `node_height` the rails of a node of one slot. A node of
/// its texts alone is a plain node: one slot, its box a node high. Otherwise the blocks are summed in their order with a
/// gap between two, the bottom room closes the sum, and the node spans the fewest slots, with the corridors between
/// them, that hold it; its box ends where its content ends. Top blocks run down from the top of the node, bottom
/// blocks up from the bottom room of the box, so the room the rails round up lies between the two.
#[cfg(test)]
pub fn layout(
    blocks: &[Box<dyn Block + '_>],
    width: f64,
    slot: f64,
    gap_rows: f64,
    rail: f64,
    node_height: i32,
    sizes: &SizeSettings,
) -> ContentLayout {
    padded_layout(blocks, width, slot, gap_rows, rail, node_height, sizes, [0.0; 2])
}

/// `layout` of a node in a shape whose padding keeps `[top, bottom]` pixels above and under the content: a plain
/// node stays plain while its texts hold in the slot less that room; otherwise the room adds to the content's
/// height, as a block would.
#[allow(clippy::too_many_arguments)]
pub fn padded_layout(
    blocks: &[Box<dyn Block + '_>],
    width: f64,
    slot: f64,
    gap_rows: f64,
    rail: f64,
    node_height: i32,
    sizes: &SizeSettings,
    [top, bottom]: [f64; 2],
) -> ContentLayout {
    let padded = top + bottom > 0.0;
    let holds = || blocks.iter().map(|block| block.height(width)).sum::<f64>() + top + bottom <= slot;
    if is_plain(blocks) && (!padded || holds()) {
        return ContentLayout {
            tops: vec![0.0; blocks.len()],
            height: slot,
            span: 1,
            box_height: node_height,
            heights: vec![slot; blocks.len()],
            anchors: blocks.iter().map(|block| block.anchor()).collect(),
            plain: true,
            centred: true,
            gap: sizes.content_gap_pixels,
            bottom: sizes.content_bottom_pixels,
            box_pixels: node_height as f64 * rail,
            top: 0.0,
        };
    }
    let heights: Vec<f64> = blocks.iter().map(|block| block.height(width)).collect();
    let height = top + stacked_height(&heights, sizes.content_gap_pixels) + sizes.content_bottom_pixels + bottom;
    let span = (((height + gap_rows) / (slot + gap_rows)).ceil() as i32).max(1);
    let box_height = if span == 1 { node_height } else { ((height / rail).ceil() as i32).max(node_height) };
    let anchors: Vec<Anchor> = blocks.iter().map(|block| block.anchor()).collect();
    let (room, box_pixels) = ([sizes.content_gap_pixels, sizes.content_bottom_pixels + bottom], box_height as f64 * rail);
    ContentLayout {
        tops: stack(top, &heights, &anchors, box_pixels - top, room),
        height,
        span,
        box_height,
        heights,
        anchors,
        plain: false,
        centred: true,
        gap: room[0],
        bottom: room[1],
        box_pixels,
        top,
    }
}

/// The height of blocks of these heights one under another, a gap between two: summed in their order.
fn stacked_height(heights: &[f64], gap: f64) -> f64 {
    let mut height = heights.first().copied().unwrap_or(0.0);
    for &block in heights.iter().skip(1) {
        height = height + gap + block;
    }
    height
}

/// The widths a common width is chosen from: the multiples of `step` from `min` up, one after another.
fn widths(min: f64, step: f64) -> impl Iterator<Item = f64> {
    std::iter::successors(Some((min / step).ceil() * step), move |width| Some(width + step))
}

/// The common width of the nodes of a diagram: the smallest multiple of `step` from `min` up to `widest` at which
/// every block of every node fits. None — no such width.
pub fn common_width(nodes: &[Vec<Box<dyn Block + '_>>], min: f64, widest: f64, step: f64) -> Option<f64> {
    widths(min, step)
        .take_while(|&width| width <= widest)
        .find(|&width| nodes.iter().all(|blocks| blocks.iter().all(|block| block.fits(width))))
}

/// The last width `common_width` tries: the largest multiple of `step` from `min` up that is no wider than
/// `widest`. The nodes take it when no width fits them all.
pub fn widest_width(min: f64, widest: f64, step: f64) -> f64 {
    widths(min, step).find(|&width| width > widest).map_or(widest, |beyond| beyond - step)
}

/// The text of a node as the text functions read it.
pub(crate) fn node_text(node: &SpecNode) -> NodeText<'_> {
    NodeText {
        name: &node.name,
        description: node.description.as_deref(),
        technology: node.technology.as_deref(),
        has_icon: node.logo.is_some(),
        has_picture: node.picture.is_some(),
    }
}

/// Width the text of a node has in a node this wide, one slot `slot` high: all of it, or what is left beside the
/// picture.
pub(crate) fn text_width_of(node: &SpecNode, width: f64, slot: f64) -> f64 {
    match node.picture {
        Some(_) => text::width_beside_picture(width, slot),
        None => width,
    }
}

/// The head of a node: its name, description, technology and picture. It fits a width while its name keeps to the
/// rule of names and its description has the lines the name leaves; it is as high as these lines stand in it, or a
/// whole slot beside a picture.
pub struct Head<'a> {
    node: &'a SpecNode,
    /// Height of one slot, pixels: the room of the texts and the picture.
    slot: f64,
    name_fit: NameFit,
    /// The texts stand in a column beside the picture with more under them: the head is as high as its lines.
    in_column: bool,
}

impl Block for Head<'_> {
    fn fits(&self, width: f64) -> bool {
        text::node_fits_width(&node_text(self.node), text_width_of(self.node, width, self.slot), self.name_fit)
    }

    fn height(&self, width: f64) -> f64 {
        let lines = text::node_lines(&node_text(self.node), text_width_of(self.node, width, self.slot), self.name_fit);
        text::table_top_height(&lines, self.node.picture.is_some() && !self.in_column, self.slot)
    }

    fn plain(&self) -> bool {
        true
    }
}

/// A picture with a column of blocks beside it: the picture at the left of the node, the blocks one under another
/// in the width the picture leaves, a gap between two. Each block of the column is measured by the width of the
/// node and knows the room the picture takes from it. It fits a width in which every block of the column fits, and
/// it is as high as the taller of the picture and the column.
pub struct BesidePicture<'a> {
    /// The height of the picture from the top of the node: its square under the pad above it. The bottom room of the
    /// node is the pad under it.
    picture: f64,
    column: Vec<Box<dyn Block + 'a>>,
    /// Between two blocks of the column, pixels.
    gap: f64,
}

impl Block for BesidePicture<'_> {
    fn fits(&self, width: f64) -> bool {
        self.column.iter().all(|block| block.fits(width))
    }

    fn height(&self, width: f64) -> f64 {
        let heights: Vec<f64> = self.column.iter().map(|block| block.height(width)).collect();
        self.picture.max(stacked_height(&heights, self.gap))
    }
}

/// A block of a node in a shape: measured in the width the shape's padding leaves it, `by` pixels less.
struct Narrowed<'a> {
    inner: Box<dyn Block + 'a>,
    by: f64,
}

impl Block for Narrowed<'_> {
    fn fits(&self, width: f64) -> bool {
        self.inner.fits(width - self.by)
    }

    fn height(&self, width: f64) -> f64 {
        self.inner.height(width - self.by)
    }

    fn anchor(&self) -> Anchor {
        self.inner.anchor()
    }

    fn plain(&self) -> bool {
        self.inner.plain()
    }
}

/// The content of a figure — a shape with its text beside it or none: a plain node of one slot whose name asks for
/// no width; it is fitted into the room beside the figure when drawn.
struct Figure;

impl Block for Figure {
    fn fits(&self, _width: f64) -> bool {
        true
    }

    fn height(&self, _width: f64) -> f64 {
        0.0
    }

    fn plain(&self) -> bool {
        true
    }
}

/// The table of a node: its rows at one step. It fits a node that holds every cell whole.
pub struct Table {
    rows: usize,
    /// Width of the node that holds the whole table, pixels.
    width: f64,
}

impl Block for Table {
    fn fits(&self, width: f64) -> bool {
        self.width <= width
    }

    fn height(&self, _width: f64) -> f64 {
        text::NODE_TABLE_FONT + (self.rows as f64 - 1.0) * text::NODE_TABLE_LINE_STEP
    }
}

/// The height of a capital of the font, in ems: a line of text stands centred in its room by its capitals.
pub const CAP_HEIGHT: f64 = 0.73;

/// The sizes of the children of a node, pixels, as the model gives them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChildSizes {
    pub name_font: f64,
    pub description_font: f64,
    /// From the baseline of the name to that of the description.
    pub line_step: f64,
    /// Above and below the text inside a frame.
    pub padding: f64,
    /// Left and right of the text inside a frame.
    pub inset: f64,
    /// Between two frames.
    pub gap: f64,
    /// The side of the type mark and of the brand icon, and the room after or before them.
    pub mark: f64,
    pub mark_gap: f64,
    /// The legs of the cut corner of a child.
    pub corner: f64,
}

impl ChildSizes {
    pub fn of(sizes: &SizeSettings) -> ChildSizes {
        ChildSizes {
            name_font: sizes.child_name_font_pixels,
            description_font: sizes.child_description_font_pixels,
            line_step: sizes.child_line_step_pixels,
            padding: sizes.child_padding_pixels,
            inset: sizes.child_inset_pixels,
            gap: sizes.child_gap_pixels,
            mark: sizes.child_mark_pixels,
            mark_gap: sizes.child_mark_gap_pixels,
            corner: sizes.child_corner_pixels,
        }
    }

    /// The height of the frame of a child: its name, and its description under it, inside the padding.
    pub fn frame_height(&self, child: &SpecChild) -> f64 {
        let lines = match child.description {
            Some(_) => self.line_step,
            None => 0.0,
        };
        2.0 * self.padding + self.name_font + lines
    }

    /// The top of every frame from the top of the block, and its height: one under another, a gap between two.
    pub fn frames(&self, children: &[SpecChild]) -> Vec<(f64, f64)> {
        let mut top = 0.0;
        children
            .iter()
            .map(|child| {
                let frame = (top, self.frame_height(child));
                top += frame.1 + self.gap;
                frame
            })
            .collect()
    }

    /// The width the text of a child has in a node this wide: the frame between the side paddings of a table,
    /// less the insets, the type mark and the brand icon.
    pub fn text_room(&self, child: &SpecChild, width: f64) -> f64 {
        let marks = [child.node_type.is_some(), child.logo.is_some()].iter().filter(|&&mark| mark).count() as f64;
        width - 2.0 * text::NODE_TABLE_PADDING - 2.0 * self.inset - marks * (self.mark + self.mark_gap)
    }

    /// The name and the description of a child stand whole on their lines in a node this wide: they never wrap
    /// and never shrink.
    pub fn fits(&self, child: &SpecChild, width: f64) -> bool {
        let room = self.text_room(child, width);
        text::text_width(&child.name, self.name_font) <= room
            && child.description.as_ref().is_none_or(|text| text::text_width(text, self.description_font) <= room)
    }
}

/// The children of a node: frames one under another, each of one or two lines. They fit a node in which every
/// name and description stands whole.
pub struct Children<'a> {
    children: &'a [SpecChild],
    sizes: ChildSizes,
}

impl Block for Children<'_> {
    fn fits(&self, width: f64) -> bool {
        self.children.iter().all(|child| self.sizes.fits(child, width))
    }

    fn height(&self, _width: f64) -> f64 {
        self.sizes.frames(self.children).last().map_or(0.0, |(top, height)| top + height)
    }
}

/// The sizes of the plates of tags, pixels, as the model gives them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagSizes {
    /// The height of a plate and of a line of plates.
    pub plate_height: f64,
    /// The font of a label.
    pub font: f64,
    /// Left and right inside a plate.
    pub padding: f64,
    /// The side of the square of a picture, and the room between it and the label.
    pub picture: f64,
    pub picture_gap: f64,
    /// Between two plates of a line, and between two lines.
    pub gap: f64,
    pub line_gap: f64,
    /// The radius of the corners of a plate.
    pub corner: f64,
}

impl TagSizes {
    pub fn of(tags: &TagSettings) -> TagSizes {
        TagSizes {
            plate_height: tags.plate_height_pixels,
            font: tags.font_pixels,
            padding: tags.plate_padding_pixels,
            picture: tags.picture_pixels,
            picture_gap: tags.picture_gap_pixels,
            gap: tags.gap_pixels,
            line_gap: tags.line_gap_pixels,
            corner: tags.corner_pixels,
        }
    }

    /// The width of the plate of a tag: its picture and its label, the gap between them when it has both, inside the
    /// paddings.
    pub fn plate_width(&self, tag: &SpecTag) -> f64 {
        let picture = match tag.picture {
            Some(_) => self.picture,
            None => 0.0,
        };
        let gap = match (&tag.picture, &tag.label) {
            (Some(_), Some(_)) => self.picture_gap,
            _ => 0.0,
        };
        let label = tag.label.as_ref().map_or(0.0, |label| text::text_width(label, self.font));
        2.0 * self.padding + picture + gap + label
    }

    /// The plates of these tags in a room this wide, line by line: each the place of its tag in `tags`, its left
    /// edge from the left of the room and its width. A line takes plates left to right while the next one fits
    /// after a gap; a plate that does not starts the next line. The height of the block and the places drawn both
    /// come from here.
    pub fn plate_lines(&self, tags: &[&SpecTag], room: f64) -> Vec<Vec<(usize, f64, f64)>> {
        let mut lines: Vec<Vec<(usize, f64, f64)>> = Vec::new();
        let mut right = 0.0;
        for (index, tag) in tags.iter().enumerate() {
            let plate = self.plate_width(tag);
            match lines.last_mut() {
                Some(line) if right + self.gap + plate <= room => {
                    line.push((index, right + self.gap, plate));
                    right += self.gap + plate;
                }
                _ => {
                    lines.push(vec![(index, 0.0, plate)]);
                    right = plate;
                }
            }
        }
        lines
    }

    /// The height of so many lines of plates, with the gaps between them.
    pub fn lines_height(&self, lines: usize) -> f64 {
        match lines {
            0 => 0.0,
            lines => lines as f64 * self.plate_height + (lines - 1) as f64 * self.line_gap,
        }
    }
}

/// The tags of a node as it lists them, each once, with its place among the tags of the diagram: the place picks
/// its palette colour. An id the diagram does not define is left out.
pub fn node_tags<'a>(node: &SpecNode, defined: &'a [SpecTag]) -> Vec<(usize, &'a SpecTag)> {
    let mut tags: Vec<(usize, &SpecTag)> = Vec::new();
    for id in &node.tags {
        if let Some(place) = defined.iter().position(|tag| &tag.id == id)
            && tags.iter().all(|(other, _)| *other != place)
        {
            tags.push((place, &defined[place]));
        }
    }
    tags
}

/// Whether the tags of a node stand in the column beside its picture, under its texts: a node with a picture,
/// tags and nothing else under its texts. Otherwise they stand across the node.
pub fn tags_beside_picture(node: &SpecNode) -> bool {
    node.picture.is_some() && node.table.is_empty() && node.children.is_empty() && !node.tags.is_empty()
}

/// The room the plates of a node leave at its left and its right, pixels, in a node whose picture stands in one slot
/// `slot` high: the side paddings of a table across the node; beside the picture, the picture with its pads at the
/// left — the plates start where the texts start — and one pad at the right.
pub fn tag_insets(node: &SpecNode, slot: f64) -> [f64; 2] {
    match tags_beside_picture(node) {
        true => [text::picture_side(slot) + 2.0 * text::NODE_PICTURE_PAD, text::NODE_PICTURE_PAD],
        false => [text::NODE_TABLE_PADDING; 2],
    }
}

/// The room of the plates in a node this wide with these insets.
pub fn tag_room(width: f64, [left, right]: [f64; 2]) -> f64 {
    width - (left + right)
}

/// The tags of a node: plates wrapped onto as many lines as their room needs, at the bottom of the node or of the
/// column they stand in. They fit a node in which the widest plate stands whole in their room.
pub struct Tags<'a> {
    tags: Vec<&'a SpecTag>,
    sizes: TagSizes,
    /// The room the node leaves at the left and the right of the plates.
    insets: [f64; 2],
}

impl Block for Tags<'_> {
    fn fits(&self, width: f64) -> bool {
        self.tags.iter().all(|tag| self.sizes.plate_width(tag) <= tag_room(width, self.insets))
    }

    fn height(&self, width: f64) -> f64 {
        self.sizes.lines_height(self.sizes.plate_lines(&self.tags, tag_room(width, self.insets)).len())
    }

    fn anchor(&self) -> Anchor {
        Anchor::Bottom
    }
}

/// What the blocks of a node are measured by besides the node itself: the sizes of children and of plates, and the
/// gap between two blocks of a column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentSizes {
    pub children: ChildSizes,
    pub tags: TagSizes,
    pub gap: f64,
    /// The side of the square of a figure, pixels.
    pub figure: f64,
}

impl ContentSizes {
    pub fn of(sizes: &SizeSettings, tags: &TagSettings) -> ContentSizes {
        ContentSizes { children: ChildSizes::of(sizes), tags: TagSizes::of(tags), gap: sizes.content_gap_pixels, figure: sizes.figure_size_pixels }
    }
}

/// The blocks of a node in their order: the head, then the table or the children if it has them, then its tags. A
/// node with a picture, tags and nothing else holds its tags in the column beside the picture, under its texts.
/// `defined` — the tags of the diagram, `slot` the height of the slot the picture stands in, `name_fit` the rule of
/// names.
pub fn node_blocks<'a>(
    node: &'a SpecNode,
    defined: &'a [SpecTag],
    slot: f64,
    name_fit: NameFit,
    sizes: ContentSizes,
) -> Vec<Box<dyn Block + 'a>> {
    if node.shape.as_ref().is_some_and(|shape| shape.text.is_figure()) {
        return vec![Box::new(Figure)];
    }
    let blocks = unshaped_blocks(node, defined, slot, name_fit, sizes);
    match node.shape.as_ref().map(|shape| shape.padding[1] + shape.padding[3]).filter(|by| *by > 0.0) {
        Some(by) => blocks.into_iter().map(|inner| Box::new(Narrowed { inner, by }) as Box<dyn Block + 'a>).collect(),
        None => blocks,
    }
}

/// The blocks of a node as a node of no shape has them.
fn unshaped_blocks<'a>(
    node: &'a SpecNode,
    defined: &'a [SpecTag],
    slot: f64,
    name_fit: NameFit,
    sizes: ContentSizes,
) -> Vec<Box<dyn Block + 'a>> {
    let tags: Vec<&SpecTag> = node_tags(node, defined).into_iter().map(|(_, tag)| tag).collect();
    let insets = tag_insets(node, slot);
    if tags_beside_picture(node) && !tags.is_empty() {
        let column: Vec<Box<dyn Block + 'a>> = vec![
            Box::new(Head { node, slot, name_fit, in_column: true }),
            Box::new(Tags { tags, sizes: sizes.tags, insets }),
        ];
        let picture = text::NODE_PICTURE_PAD + text::picture_side(slot);
        return vec![Box::new(BesidePicture { picture, column, gap: sizes.gap })];
    }
    let mut blocks: Vec<Box<dyn Block + 'a>> = vec![Box::new(Head { node, slot, name_fit, in_column: false })];
    if !node.table.is_empty() {
        blocks.push(Box::new(Table {
            rows: node.table.len(),
            width: text::table_node_width(&node.table),
        }));
    }
    if !node.children.is_empty() {
        blocks.push(Box::new(Children { children: &node.children, sizes: sizes.children }));
    }
    if !tags.is_empty() {
        blocks.push(Box::new(Tags { tags, sizes: sizes.tags, insets }));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::sizes::{RailSizes, node_table_layout};
    use crate::spec::DiagramSpec;
    use crate::spec::tests::spec_from_json;
    use crate::text::{NAME_ON_ONE_LINE, NODE_TABLE_FONT, NODE_TABLE_LINE_STEP, NODE_TABLE_RULE_GAP};

    /// A block of a fixed height and narrowest width.
    struct Fixed {
        height: f64,
        narrowest: f64,
        anchor: Anchor,
    }

    impl Block for Fixed {
        fn fits(&self, width: f64) -> bool {
            self.narrowest <= width
        }
        fn height(&self, _width: f64) -> f64 {
            self.height
        }
        fn anchor(&self) -> Anchor {
            self.anchor
        }
    }

    fn fixed(height: f64, anchor: Anchor) -> Box<dyn Block> {
        Box::new(Fixed { height, narrowest: 0.0, anchor })
    }

    /// The sizes of the built-in model: one slot, the corridor between two slots, a rail, a node in rails.
    fn model_slot(settings: &Settings) -> (f64, f64, f64, i32) {
        let sizes = &settings.sizes;
        let rail = sizes.rail_pixels;
        let slot = (sizes.node_height_pixels / (2.0 * rail)).ceil() * 2.0 * rail;
        (slot, sizes.row_gap_rails as f64 * rail, rail, (slot / rail).round() as i32)
    }

    /// The height, span and box of a table node as they were found before the content rule.
    /// The table node as it was laid out before the content blocks, its room under the last row the model's.
    fn old_table_node(top: f64, rows: usize, slot: f64, gap: f64, rail: f64, node_height: i32, bottom: f64) -> (f64, i32, i32) {
        let height = top + NODE_TABLE_RULE_GAP + NODE_TABLE_FONT + (rows as f64 - 1.0) * NODE_TABLE_LINE_STEP + bottom;
        let span = (((height + gap) / (slot + gap)).ceil() as i32).max(1);
        let box_height = if span == 1 { node_height } else { ((height / rail).ceil() as i32).max(node_height) };
        (height, span, box_height)
    }

    fn node_json(name: &str, description: Option<&str>, technology: Option<&str>, picture: bool, rows: usize) -> String {
        let mut fields = vec![format!(r#""id":"n","name":"{name}""#)];
        fields.extend(description.map(|text| format!(r#""description":"{text}""#)));
        fields.extend(technology.map(|text| format!(r#""technology":"{text}""#)));
        if picture {
            fields.push(r#""picture":"crate""#.to_string());
        }
        if rows > 0 {
            let rows: Vec<String> = (0..rows).map(|row| format!(r#"["bay {row}","<b>sealed</b>","{}"]"#, "x".repeat(row % 7))).collect();
            fields.push(format!(r#""table":[{}]"#, rows.join(",")));
        }
        format!("{{{}}}", fields.join(","))
    }

    #[test]
    fn a_node_of_its_head_alone_is_plain() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let spec = spec_from_json(&format!(r#"{{"nodes":[{}]}}"#, node_json("Dock", Some("berths ships"), None, false, 0)));
        let blocks = node_blocks(&spec.nodes[0], &[], slot, NAME_ON_ONE_LINE, ContentSizes::of(&settings.sizes, &settings.tags));
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
        assert_eq!((content.tops.clone(), content.height, content.span, content.box_height), (vec![0.0], slot, 1, node_height));
        assert!(content.plain());
        assert_eq!(content.tops_from(30.0), [30.0]);
    }

    #[test]
    fn a_stretched_box_keeps_its_top_blocks_and_moves_its_bottom_blocks() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let blocks = vec![fixed(20.0, Anchor::Top), fixed(30.0, Anchor::Top), fixed(12.0, Anchor::Bottom)];
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
        let taller = content.clone().stretched(content.box_height + 3);
        assert_eq!(taller.box_height, content.box_height + 3);
        assert_eq!(taller.tops[..2], content.tops[..2]);
        assert_eq!(taller.tops[2], content.tops[2] + 3.0 * rail);
        assert_eq!((taller.height, taller.span), (content.height, content.span));
        assert_eq!(content.clone().stretched(content.box_height - 1), content);
    }

    #[test]
    fn table_nodes_keep_their_heights_spans_and_boxes() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let names = ["Dock", "Customs clearance and cargo manifest registry"];
        let descriptions = [None, Some("holds the berths"), Some("holds every berth, every crane and every manifest of the cargo that passes the quay")];
        let fits = [NAME_ON_ONE_LINE, NameFit { lines: 2, smallest_font: text::NODE_NAME_FONT.minimum }];
        for rows in [1, 4, 10, 25] {
            for name in names {
                for description in descriptions {
                    for technology in [None, Some("Rust")] {
                        for picture in [false, true] {
                            let spec = spec_from_json(&format!(r#"{{"nodes":[{}]}}"#, node_json(name, description, technology, picture, rows)));
                            let node = &spec.nodes[0];
                            for name_fit in fits {
                                for width in [216.0, 264.0, 312.0, 360.0] {
                                    let blocks = node_blocks(node, &[], slot, name_fit, ContentSizes::of(&settings.sizes, &settings.tags));
                                    let content = layout(&blocks, width, slot, gap, rail, node_height, &settings.sizes);
                                    let table = node_table_layout(node, width, slot, name_fit);
                                    let (height, span, box_height) = old_table_node(table.top_height, rows, slot, gap, rail, node_height, settings.sizes.content_bottom_pixels);
                                    assert_eq!(content.height.to_bits(), height.to_bits(), "{name} {rows} rows at {width}");
                                    assert_eq!((content.span, content.box_height), (span, box_height));
                                    assert_eq!(content.tops[1], table.top_height + NODE_TABLE_RULE_GAP);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The heads of every name font, every count of name and description lines, with and without a technology, and
    /// over a picture: the sum of the rule is the old sum to the last bit.
    #[test]
    fn the_sum_keeps_the_old_order_of_additions() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let mut tops = vec![slot];
        for tenths in 60..=110 {
            let size = tenths as f64 / 10.0;
            for lines in [1.0, 2.0] {
                let name = size + (lines - 1.0) * (size + text::NODE_NAME_LINE_GAP);
                for technology in [0.0, text::NODE_TECHNOLOGY_ROOM] {
                    tops.push(name + technology);
                    for description in [1.0, 2.0, 3.0] {
                        tops.push(name + description * text::NODE_DESCRIPTION_LINE_STEP + technology);
                    }
                }
            }
        }
        for top in tops {
            for rows in 1..=200 {
                let blocks: Vec<Box<dyn Block>> = vec![fixed(top, Anchor::Top), Box::new(Table { rows, width: 0.0 })];
                let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
                let (height, span, box_height) = old_table_node(top, rows, slot, gap, rail, node_height, settings.sizes.content_bottom_pixels);
                assert_eq!(content.height.to_bits(), height.to_bits(), "top {top}, {rows} rows");
                assert_eq!((content.span, content.box_height), (span, box_height));
            }
        }
    }

    #[test]
    fn bottom_blocks_stand_on_the_bottom_room() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let sizes = &settings.sizes;
        let blocks = vec![fixed(40.0, Anchor::Top), fixed(30.0, Anchor::Top), fixed(20.0, Anchor::Bottom), fixed(14.0, Anchor::Bottom)];
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, sizes);
        let height = 40.0 + 30.0 + 20.0 + 14.0 + 3.0 * sizes.content_gap_pixels + sizes.content_bottom_pixels;
        assert_eq!(content.height, height);
        assert_eq!(content.span, 2);
        assert_eq!(content.box_height, (height / rail).ceil() as i32);
        let bottom = content.box_height as f64 * rail - sizes.content_bottom_pixels;
        assert_eq!(content.tops[0], 0.0);
        assert_eq!(content.tops[1], 40.0 + sizes.content_gap_pixels);
        assert_eq!(content.tops[3], bottom - 14.0);
        assert_eq!(content.tops[2], bottom - 14.0 - sizes.content_gap_pixels - 20.0);
        assert!(content.tops[2] >= content.tops[1] + 30.0 + sizes.content_gap_pixels);
    }

    /// The common width as it was searched before the content rule.
    fn old_common_width(spec: &DiagramSpec, settings: &SizeSettings, slot: f64) -> f64 {
        let step = settings.rail_pixels * 2.0;
        let widest = match spec.nodes.iter().any(|node| !node.table.is_empty()) {
            true => settings.node_width_max_table_pixels,
            false => settings.node_width_max_pixels,
        };
        let mut width = (settings.node_width_min_pixels / step).ceil() * step;
        while width <= widest {
            if spec.nodes.iter().all(|node| {
                text::node_fits_width(&node_text(node), text_width_of(node, width, slot), NAME_ON_ONE_LINE)
                    && (node.table.is_empty() || text::table_node_width(&node.table) <= width)
            }) {
                return width;
            }
            width += step;
        }
        width - step
    }

    #[test]
    fn the_common_width_is_the_old_one() {
        let settings = Settings::load(None).unwrap();
        let (slot, ..) = model_slot(&settings);
        let wide_row = format!(r#"{{"id":"w","name":"Ledger","table":[["{}","pressurised"]]}}"#, "manifest-".repeat(6));
        let too_long = format!(r#"{{"id":"l","name":"{}","table":[["{}"]]}}"#, "Orbital ".repeat(12), "y".repeat(80));
        let specs = [
            format!(r#"{{"nodes":[{},{}]}}"#, node_json("Quay", Some("loads the freighters"), Some("Go"), false, 3), wide_row),
            format!(r#"{{"nodes":[{},{{"id":"d","name":"Dock"}}]}}"#, node_json("Customs clearance office", Some("checks every manifest"), None, true, 6)),
            format!(r#"{{"nodes":[{},{}]}}"#, too_long, node_json("Crane", None, None, false, 2)),
        ];
        let mut widths = Vec::new();
        for text in &specs {
            let spec = spec_from_json(text);
            let width = RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid).node_width_pixels;
            assert_eq!(width.to_bits(), old_common_width(&spec, &settings.sizes, slot).to_bits(), "{text}");
            widths.push(width);
        }
        // The specs reach a wider width than the plain one, and the last one fits no width.
        assert!(widths[0] > settings.sizes.node_width_max_pixels);
        assert!(widths[2] <= settings.sizes.node_width_max_table_pixels);
        let spec = spec_from_json(&specs[2]);
        let blocks: Vec<Vec<Box<dyn Block>>> = spec.nodes.iter().map(|node| node_blocks(node, &[], slot, NAME_ON_ONE_LINE, ContentSizes::of(&settings.sizes, &settings.tags))).collect();
        let sizes = &settings.sizes;
        let step = sizes.rail_pixels * 2.0;
        assert_eq!(common_width(&blocks, sizes.node_width_min_pixels, sizes.node_width_max_table_pixels, step), None);
    }

    /// Children stand one under another under the texts: the node is as tall as the frames with their gaps, and a
    /// child whose line does not stand whole in a width does not fit it.
    #[test]
    fn children_are_frames_one_under_another() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let sizes = ChildSizes::of(&settings.sizes);
        let spec = spec_from_json(
            r#"{"nodes":[{"id":"n","name":"Dock","children":[{"name":"Crane"},{"name":"Berth planner","description":"slots by hull","type":"backend","_logo":"go"},{"name":"Tug"}]}]}"#,
        );
        let node = &spec.nodes[0];
        let frames = sizes.frames(&node.children);
        let one = 2.0 * sizes.padding + sizes.name_font;
        assert_eq!(frames, [(0.0, one), (one + sizes.gap, one + sizes.line_step), (2.0 * one + sizes.line_step + 2.0 * sizes.gap, one)]);
        let blocks = node_blocks(node, &[], slot, NAME_ON_ONE_LINE, ContentSizes { children: sizes, ..ContentSizes::of(&settings.sizes, &settings.tags) });
        assert_eq!(blocks.len(), 2);
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
        let head = blocks[0].height(240.0);
        let children = 3.0 * one + sizes.line_step + 2.0 * sizes.gap;
        assert_eq!(content.height, head + settings.sizes.content_gap_pixels + children + settings.sizes.content_bottom_pixels);
        assert_eq!(content.tops[1], head + settings.sizes.content_gap_pixels);
        assert_eq!(content.tops_from(100.0)[1], 100.0 + head + settings.sizes.content_gap_pixels);
        // The text of the second child has the room the mark and the icon leave.
        let room = sizes.text_room(&node.children[1], 240.0);
        assert_eq!(room, 240.0 - 2.0 * text::NODE_TABLE_PADDING - 2.0 * sizes.inset - 2.0 * (sizes.mark + sizes.mark_gap));
        assert!(blocks[1].fits(240.0));
        let long = spec_from_json(&format!(r#"{{"nodes":[{{"id":"n","name":"Dock","children":[{{"name":"{}"}}]}}]}}"#, "x".repeat(80)));
        assert!(!node_blocks(&long.nodes[0], &[], slot, NAME_ON_ONE_LINE, ContentSizes { children: sizes, ..ContentSizes::of(&settings.sizes, &settings.tags) })[1].fits(settings.sizes.node_width_max_table_pixels));
    }

    /// Plates follow one another with a gap and wrap exactly when the next one would pass the room; the block is as
    /// high as its lines.
    #[test]
    fn plates_wrap_when_the_next_one_does_not_fit() {
        let settings = Settings::load(None).unwrap();
        let sizes = TagSizes::of(&settings.tags);
        let spec = spec_from_json(
            r#"{"tags":[{"id":"a","label":"public"},{"id":"b","picture":"moon"},{"id":"c","label":"night","picture":"moon"},{"id":"d","label":"critical"}],
                "nodes":[{"id":"n","name":"Dock","tags":["a","b","c","d","a"]}]}"#,
        );
        let tags: Vec<&SpecTag> = node_tags(&spec.nodes[0], &spec.tags).into_iter().map(|(_, tag)| tag).collect();
        assert_eq!(tags.len(), 4, "a repeated tag is drawn once");
        let widths: Vec<f64> = tags.iter().map(|tag| sizes.plate_width(tag)).collect();
        assert_eq!(widths[0], 2.0 * sizes.padding + text::text_width("public", sizes.font));
        assert_eq!(widths[1], 2.0 * sizes.padding + sizes.picture);
        assert_eq!(widths[2], 2.0 * sizes.padding + sizes.picture + sizes.picture_gap + text::text_width("night", sizes.font));
        // A width whose room holds the first three plates exactly, and one a hair narrower.
        let three = widths[0] + widths[1] + widths[2] + 2.0 * sizes.gap;
        let wide = three + 2.0 * text::NODE_TABLE_PADDING;
        let lines = sizes.plate_lines(&tags, three);
        assert_eq!(lines.iter().map(Vec::len).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(lines[0][1], (1, widths[0] + sizes.gap, widths[1]));
        assert_eq!(lines[1][0], (3, 0.0, widths[3]));
        assert_eq!(sizes.plate_lines(&tags, three - 0.01).iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        let block = Tags { tags: tags.clone(), sizes, insets: [text::NODE_TABLE_PADDING; 2] };
        assert_eq!(block.height(wide), 2.0 * sizes.plate_height + sizes.line_gap);
        assert_eq!(block.anchor(), Anchor::Bottom);
        assert!(block.fits(widths[3] + 2.0 * text::NODE_TABLE_PADDING) && !block.fits(widths[3] + 2.0 * text::NODE_TABLE_PADDING - 0.01));
    }

    /// A node of its head and tags is a node of content: its plates stand on the bottom room of its box, and it spans
    /// the slots its content needs.
    #[test]
    fn a_tagged_node_spans_the_slots_its_content_needs() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let sizes = ContentSizes::of(&settings.sizes, &settings.tags);
        let many: Vec<String> = (0..12).map(|index| format!(r#"{{"id":"t{index}","label":"category {index}"}}"#)).collect();
        let ids: Vec<String> = (0..12).map(|index| format!(r#""t{index}""#)).collect();
        for (count, span) in [(1, 1), (12, 2)] {
            let spec = spec_from_json(&format!(
                r#"{{"tags":[{}],"nodes":[{{"id":"n","name":"Dock","description":"berths ships","tags":[{}]}}]}}"#,
                many.join(","),
                ids[..count].join(",")
            ));
            let blocks = node_blocks(&spec.nodes[0], &spec.tags, slot, NAME_ON_ONE_LINE, sizes);
            assert_eq!(blocks.len(), 2);
            let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
            let head = blocks[0].height(240.0);
            let plates = blocks[1].height(240.0);
            assert_eq!(content.height, head + settings.sizes.content_gap_pixels + plates + settings.sizes.content_bottom_pixels);
            assert_eq!(content.span, span, "{count} tags");
            assert!(!content.plain());
            let bottom = content.box_height as f64 * rail - settings.sizes.content_bottom_pixels;
            assert_eq!(content.tops[1], bottom - plates);
            // In one slot the head has the room above the plates; in two it keeps its own height at the top.
            let room = match span {
                1 => bottom - plates - settings.sizes.content_gap_pixels,
                _ => head,
            };
            assert_eq!(content.head_room(), room, "{count} tags");
        }
    }

    /// The head is centred over the bottom blocks only when nothing else stands on the top: a block under the head
    /// keeps the head at the top, in a node of one slot too.
    #[test]
    fn the_head_keeps_its_height_over_a_top_block() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let blocks = vec![fixed(20.0, Anchor::Top), fixed(10.0, Anchor::Top), fixed(14.0, Anchor::Bottom)];
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
        assert_eq!(content.span, 1);
        assert_eq!(content.head_room(), 20.0);
        let blocks = vec![fixed(20.0, Anchor::Top), fixed(14.0, Anchor::Bottom)];
        let content = layout(&blocks, 240.0, slot, gap, rail, node_height, &settings.sizes);
        assert_eq!(content.head_room(), content.tops[1] - settings.sizes.content_gap_pixels);
        assert!(content.head_room() > 20.0);
        assert_eq!(content.first_at_top().head_room(), 20.0, "kept to the top on request");
    }

    /// A node with a picture and tags holds its tags in the column beside the picture: one block, as high as the
    /// taller of the picture and the column, and never a plain node — though one block, and taller than a slot. With
    /// children the tags stand across the node under them; a node with a picture alone is plain.
    #[test]
    fn tags_beside_a_picture_make_one_block_that_is_not_plain() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let sizes = ContentSizes::of(&settings.sizes, &settings.tags);
        let many: Vec<String> = (0..12).map(|index| format!(r#"{{"id":"t{index}","label":"category {index}"}}"#)).collect();
        let ids: Vec<String> = (0..12).map(|index| format!(r#""t{index}""#)).collect();
        let node = |fields: &str| spec_from_json(&format!(r#"{{"tags":[{}],"nodes":[{{"id":"n","name":"Dock","picture":"crate"{fields}}}]}}"#, many.join(",")));
        let width = 240.0;
        let picture = text::NODE_PICTURE_PAD + text::picture_side(slot);
        for (count, span) in [(1, 1), (12, 2)] {
            let spec = node(&format!(r#","tags":[{}]"#, ids[..count].join(",")));
            assert!(tags_beside_picture(&spec.nodes[0]));
            let blocks = node_blocks(&spec.nodes[0], &spec.tags, slot, NAME_ON_ONE_LINE, sizes);
            assert_eq!(blocks.len(), 1);
            assert!(!is_plain(&blocks));
            let head = Head { node: &spec.nodes[0], slot, name_fit: NAME_ON_ONE_LINE, in_column: true }.height(width);
            let tags: Vec<&SpecTag> = spec.tags[..count].iter().collect();
            let plates = Tags { tags, sizes: sizes.tags, insets: tag_insets(&spec.nodes[0], slot) }.height(width);
            assert_eq!(blocks[0].height(width), picture.max(head + sizes.gap + plates));
            let content = layout(&blocks, width, slot, gap, rail, node_height, &settings.sizes);
            assert!(!content.plain(), "{count} tags");
            assert_eq!(content.span, span, "{count} tags");
            assert_eq!(content.head_room(), content.box_height as f64 * rail - settings.sizes.content_bottom_pixels);
        }
        // Beside the picture the plates have the room the texts have.
        let spec = node(r#","tags":["t0"]"#);
        assert_eq!(tag_room(width, tag_insets(&spec.nodes[0], slot)), text::width_beside_picture(width, slot));
        let spec = node(r#","tags":["t0"],"children":[{"name":"Crane"}]"#);
        assert!(!tags_beside_picture(&spec.nodes[0]));
        assert_eq!(node_blocks(&spec.nodes[0], &spec.tags, slot, NAME_ON_ONE_LINE, sizes).len(), 3);
        assert_eq!(tag_insets(&spec.nodes[0], slot), [text::NODE_TABLE_PADDING; 2]);
        let spec = node("");
        let blocks = node_blocks(&spec.nodes[0], &spec.tags, slot, NAME_ON_ONE_LINE, sizes);
        assert!(is_plain(&blocks) && layout(&blocks, width, slot, gap, rail, node_height, &settings.sizes).plain());
    }

    /// The rule sizes a node by the height of its content alone, whatever the content is: a node of a table, one of
    /// children and one of tags whose blocks need the same rails of height span the same slots in boxes of the same
    /// height. The counts are found by measuring the blocks, for every height the three kinds share.
    #[test]
    fn a_table_children_and_tags_of_one_height_size_a_node_alike() {
        let settings = Settings::load(None).unwrap();
        let (slot, gap, rail, node_height) = model_slot(&settings);
        let sizes = ContentSizes::of(&settings.sizes, &settings.tags);
        let width = 240.0;
        let most = 30;
        let head = r#""id":"n","name":"Dock","description":"berths ships""#;
        let defined: Vec<String> = (0..most).map(|index| format!(r#"{{"id":"t{index}","label":"zone {index}"}}"#)).collect();
        let node = |content: String| spec_from_json(&format!(r#"{{"tags":[{}],"nodes":[{{{head},{content}}}]}}"#, defined.join(",")));
        let list = |count: usize, item: &dyn Fn(usize) -> String| (0..count).map(item).collect::<Vec<_>>().join(",");
        let kinds: [&dyn Fn(usize) -> String; 3] = [
            &|count| format!(r#""table":[{}]"#, list(count, &|row| format!(r#"["bay {row}","sealed"]"#))),
            &|count| format!(r#""children":[{}]"#, list(count, &|child| format!(r#"{{"name":"Crane {child}"}}"#))),
            &|count| format!(r#""tags":[{}]"#, list(count, &|tag| format!(r#""t{tag}""#))),
        ];
        // Per kind, the rails of the box and the span for every count of items, by the height of the block alone.
        let measured: Vec<Vec<(i32, f64, ContentLayout)>> = kinds
            .iter()
            .map(|kind| {
                (1..=most)
                    .map(|count| {
                        let spec = node(kind(count));
                        let blocks = node_blocks(&spec.nodes[0], &spec.tags, slot, NAME_ON_ONE_LINE, sizes);
                        assert_eq!(blocks.len(), 2, "the head and one block of content");
                        let content = layout(&blocks, width, slot, gap, rail, node_height, &settings.sizes);
                        ((content.height / rail).ceil() as i32, blocks[1].height(width), content)
                    })
                    .collect()
            })
            .collect();
        let mut shared = Vec::new();
        for (rails, block, table) in &measured[0] {
            let alike: Vec<&(i32, f64, ContentLayout)> =
                measured[1..].iter().filter_map(|kind| kind.iter().find(|(other, ..)| other == rails)).collect();
            if alike.len() < 2 {
                continue;
            }
            for (_, other, content) in alike {
                assert!((other - block).abs() < rail, "the blocks need the same height within a rail");
                assert_eq!((content.span, content.box_height), (table.span, table.box_height), "{rails} rails");
            }
            shared.push(table.span);
        }
        assert!(shared.len() >= 3, "the three kinds share several heights");
        assert!(shared.contains(&1) && shared.iter().any(|&span| span > 1), "of one slot and of more: {shared:?}");
    }

    #[test]
    fn the_widest_width_is_the_last_one_tried() {
        assert_eq!(widest_width(210.0, 360.0, 24.0), 360.0);
        assert_eq!(widest_width(210.0, 264.0, 24.0), 264.0);
        assert_eq!(widest_width(210.0, 250.0, 24.0), 240.0);
        let blocks: Vec<Vec<Box<dyn Block>>> = vec![vec![Box::new(Fixed { height: 10.0, narrowest: 250.0, anchor: Anchor::Top })]];
        assert_eq!(common_width(&blocks, 210.0, 360.0, 24.0), Some(264.0));
        assert_eq!(common_width(&blocks, 210.0, 250.0, 24.0), None);
    }
}
