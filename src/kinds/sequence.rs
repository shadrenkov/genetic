//! A sequence: spec → geometry at once, without a search. The nodes stand in a row in the order of the spec, a
//! trunk goes down from each, and the relations are steps between the trunks in the order of the spec: a
//! horizontal arrow a notch below the arrow before it, lower only for what is drawn above it, with its label
//! right above it. A relation of a node to itself is a hook beside its trunk with the label to the right of it.
//! The activations — the bars on the trunks — are read from the order of the arrows. Nothing here places, routes
//! or scores: every size is a text size or a key of the `[sequence]` section of the model.

use crate::content::{self, ContentLayout};
use crate::picture::{BarGeometry, EdgeGeometry, EdgeLabelGeometry, FrameGeometry, GeometryFile, NodeGeometry, TextBoxGeometry, TrunkGeometry};
use crate::drawing::geometry::{check_types, finish_geometry, node_geometry};
use crate::pixels::round;
use crate::pixels::{Area, EPSILON};
use crate::settings::Settings;
use crate::sizes::{FrameOffsets, RailSizes};
use crate::spec::{DiagramSpec, SignalWords, SpecNode, Switch, block_steps, container_places};
use crate::text::{self, EdgeLabelShape};
use crate::looks::arrow_head;

/// A label may take this many lines more than it needs on its whole arrow to stand between two trunks.
const GAP_LINES: f64 = 1.0;

/// A box of a sequence ends where its content ends, to the pixel: the content rule measures it in rails of one
/// pixel, so the blocks that stand on its bottom stand on the bottom of the box drawn.
const BOX_RAIL: f64 = 1.0;

/// The spec as a sequence draws it: a box holds its texts, its table and its tags, never children. A spec without
/// children is borrowed as it is.
fn without_children(spec: &DiagramSpec) -> std::borrow::Cow<'_, DiagramSpec> {
    if spec.nodes.iter().all(|node| node.children.is_empty()) {
        return std::borrow::Cow::Borrowed(spec);
    }
    let mut drawn = spec.clone();
    for node in &mut drawn.nodes {
        node.children.clear();
    }
    std::borrow::Cow::Owned(drawn)
}

/// The fields of a node a sequence does not draw, one warning per node.
pub fn field_warnings(spec: &DiagramSpec) -> Vec<String> {
    let with_children = spec.nodes.iter().filter(|node| !node.children.is_empty());
    with_children.map(|node| format!("node {}: a sequence does not draw children", node.id)).collect()
}

/// The label of a step and its left edge. `whole` — the room of the label on its arrow: from one end of the
/// arrow to the other, an inset from the one and the head from the other. `middle` — the middle of the arrow.
/// `gaps` — the same room cut by the trunks the arrow crosses and by their bars, from the source of the arrow
/// on, each with the middle of the gap between its two trunks. `shapes` is not empty.
///
/// The label lies within `whole` whatever its length: it takes as many lines as that needs. One word wider than
/// the room is the exception: it is not cut and stays centred. A step over several trunks first looks for a gap
/// between two of them, where the label crosses no trunk: the gap in which it takes the fewest lines, and of such
/// gaps the nearest to the middle of the arrow, the one nearer to the source of two as near. The gap is taken
/// when it costs no more than `GAP_LINES` lines over the label on the whole arrow; otherwise the label is
/// centred on its arrow, over the trunks. A label is centred on the middle of its arrow or of its gap, and moved
/// from there only as far as the head of the arrow asks.
fn place_label(shapes: &[EdgeLabelShape], whole: [f64; 2], middle: f64, gaps: &[([f64; 2], f64)]) -> (EdgeLabelShape, f64) {
    let centred = |shape: &EdgeLabelShape, room: [f64; 2], middle: f64| {
        let left = middle - shape.width / 2.0;
        (shape.clone(), if shape.width <= room[1] - room[0] { left.clamp(room[0], room[1] - shape.width) } else { left })
    };
    let across = text::label_for(shapes, whole[1] - whole[0]).expect("a label has a variant");
    let lines = |shape: &EdgeLabelShape| (shape.height / text::EDGE_LABEL_LINE_STEP).round();
    let mut best: Option<(f64, f64, &EdgeLabelShape, [f64; 2], f64)> = None;
    for &(gap, centre) in gaps.iter().filter(|_| gaps.len() > 1) {
        let Some(shape) = text::label_for(shapes, gap[1] - gap[0]).filter(|shape| shape.width <= gap[1] - gap[0]) else { continue };
        let (count, apart) = (lines(shape), (centre - middle).abs());
        if count <= lines(across) + GAP_LINES && best.is_none_or(|(fewest, nearest, ..)| count < fewest || (count == fewest && apart < nearest - EPSILON)) {
            best = Some((count, apart, shape, gap, centre));
        }
    }
    best.map_or_else(|| centred(across, whole, middle), |(_, _, shape, gap, centre)| centred(shape, gap, centre))
}

/// A container of nodes in the row: the places of its first and last node, and the paddings and the title of
/// its frame, in rails, as in other diagrams.
struct RowFrame {
    container: usize,
    first: usize,
    last: usize,
    nesting_height: usize,
    offsets: FrameOffsets,
}

/// The containers that hold nodes, each over the places of its nodes; the spec check has made them neighbours.
/// The nesting height of a container — 1 with no container inside — sets its paddings, so a frame lies inside
/// the frame of its parent.
fn nesting_height(spec: &DiagramSpec, id: &str, depth: usize) -> usize {
    let inside = spec.containers.iter().find(|container| container.id == id).into_iter().flat_map(|container| &container.contains);
    let deepest = inside
        .filter(|member| depth > 0 && spec.containers.iter().any(|container| &container.id == *member))
        .map(|member| nesting_height(spec, member, depth - 1))
        .max();
    1 + deepest.unwrap_or(0)
}

fn row_frames(spec: &DiagramSpec, sizes: &RailSizes) -> Vec<RowFrame> {
    let count = spec.containers.len();
    spec.containers
        .iter()
        .enumerate()
        .filter_map(|(index, container)| {
            let places = container_places(spec, &container.id, count);
            let nesting_height = nesting_height(spec, &container.id, count);
            let label = container.label.as_deref().unwrap_or(&container.id);
            Some(RowFrame {
                container: index,
                first: *places.iter().min()?,
                last: *places.iter().max()?,
                nesting_height,
                offsets: sizes.frame_offsets_of(nesting_height, label, container.container_type.is_some(), None),
            })
        })
        .collect()
}

/// A block of steps: a container that holds relations. Its frame goes around its steps, the first to the last;
/// the spec check has made them follow one another. The borders are found as the steps are laid out.
struct Block {
    container: usize,
    first: usize,
    last: usize,
    nesting_height: usize,
    top: f64,
    bottom: f64,
}

/// The blocks, a block before the blocks inside it.
fn blocks(spec: &DiagramSpec) -> Vec<Block> {
    let count = spec.containers.len();
    let mut blocks: Vec<Block> = (0..count)
        .filter_map(|container| {
            let id = &spec.containers[container].id;
            let steps = block_steps(spec, id, count);
            let (first, last) = (*steps.iter().min()?, *steps.iter().max()?);
            Some(Block { container, first, last, nesting_height: nesting_height(spec, id, count), top: 0.0, bottom: 0.0 })
        })
        .collect();
    blocks.sort_by_key(|block| (block.first, std::cmp::Reverse(block.nesting_height)));
    blocks
}

/// The sides of the blocks and the left edges of their titles, known before the steps get their heights. A frame
/// is as wide as its steps: from the leftmost to the rightmost trunk they touch, with the hooks of the loops and
/// with the labels, and a padding. A block around another one keeps its borders an inset away from it, so the
/// outer one grows. The title starts just right of the leftmost trunk of the block and of the bars drawn on it at
/// the first step, so neither runs through it; a frame narrower than its title grows to the right. `reaches` —
/// the leftmost and the rightmost point of every step, its label counted, and its leftmost trunk; `bars_right` —
/// the right edge of a trunk with its bars drawn at a step.
fn block_sides(
    spec: &DiagramSpec,
    blocks: &[Block],
    reaches: &[[f64; 3]],
    bars_right: impl Fn(f64, usize) -> f64,
    model: &crate::settings::SequenceSettings,
) -> Vec<[f64; 3]> {
    let mut sides: Vec<[f64; 3]> = Vec::with_capacity(blocks.len());
    // From the last block to the first: the blocks inside a block come after it.
    for (index, block) in blocks.iter().enumerate().rev() {
        let container = &spec.containers[block.container];
        let steps = &reaches[block.first..=block.last];
        let own = steps.iter().map(|[left, right, _]| [left - model.block_side_pixels, right + model.block_side_pixels]);
        let inside = blocks[index + 1..].iter().zip(sides.iter().rev()).filter(|(inner, _)| inner.last <= block.last);
        let inside = inside.map(|(_, [left, right, _])| [left - model.block_inset_pixels, right + model.block_inset_pixels]);
        let [left, right] = own.chain(inside).fold([f64::INFINITY, f64::NEG_INFINITY], |all, one| [all[0].min(one[0]), all[1].max(one[1])]);
        let label = container.label.as_deref().unwrap_or(&container.id);
        let title = text::frame_title_width(label, false) + if container.container_type.is_some() { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 };
        let trunk = steps.iter().map(|reach| reach[2]).fold(f64::INFINITY, f64::min);
        let title_x = bars_right(trunk, block.first) + text::FRAME_TITLE_INSET;
        sides.push([round(left), round(right.max(title_x + title + text::FRAME_TITLE_INSET)), round(title_x)]);
    }
    sides.reverse();
    sides
}

/// The title of a block: its box, at the top of the frame.
fn block_title(spec: &DiagramSpec, block: &Block, title_x: f64, top: f64) -> TextBoxGeometry {
    let container = &spec.containers[block.container];
    let label = container.label.as_deref().unwrap_or(&container.id);
    let mark = if container.container_type.is_some() { text::FRAME_TITLE_MARK_ADVANCE } else { 0.0 };
    TextBoxGeometry {
        x: title_x,
        y: top + text::FRAME_TITLE_INSET,
        width: round(text::frame_title_width(label, false) + mark),
        height: text::FRAME_TITLE_HEIGHT,
        size: text::FRAME_TITLE_FONT,
    }
}

/// The frames of the blocks, once the steps have their heights. A block whose container names no line takes the
/// line of the frames of the model.
fn block_frames(spec: &DiagramSpec, blocks: &[Block], sides: &[[f64; 3]], edges: &[EdgeGeometry], model: &crate::settings::SequenceSettings) -> Vec<FrameGeometry> {
    let frames = blocks.iter().zip(sides).map(|(block, &[left, right, title_x])| {
        let place = [left, block.top, round(right - left), round(block.bottom - block.top)];
        let steps = edges[block.first..=block.last].iter().map(|edge| edge.id.clone()).collect();
        let title = block_title(spec, block, title_x, block.top);
        container_frame(&spec.containers[block.container], block.nesting_height, place, title, steps, model)
    });
    frames.collect()
}

/// The frame of a container at `[x, y, width, height]` with its title box: a frame of a row of participants, or of a
/// block of `steps`.
fn container_frame(
    container: &crate::spec::SpecContainer,
    depth: usize,
    [x, y, width, height]: [f64; 4],
    title: TextBoxGeometry,
    steps: Vec<String>,
    model: &crate::settings::SequenceSettings,
) -> FrameGeometry {
    FrameGeometry {
        id: container.id.clone(),
        lineage: container.lineage.clone(),
        label: container.label.clone().unwrap_or_else(|| container.id.clone()),
        depth,
        x,
        y,
        width,
        height,
        title,
        href: container.href.clone(),
        hint: container.hint.clone(),
        frame_type: container.container_type.clone(),
        line: container.line.unwrap_or(model.frame_line),
        step_badge: false,
        cell: false,
        band: false,
        divider: None,
        steps,
        // The frames and blocks of a sequence keep their rectangles.
        shape: None,
    }
}

/// The box of a label keeps this far from the base of the head of its arrow; its text stands farther by the
/// padding of a label.
const HEAD_GAP: f64 = 1.0;

/// The room of the label of a step on its arrow, from side to side: between the two ends of the arrow, the inset
/// of a label from the end the arrow leaves, and the length of the head with `HEAD_GAP` from the end it points
/// at. The label stands above the line by less than the head rises: beside the head it would meet it.
fn label_room(from: f64, to: f64, model: &crate::settings::SequenceSettings) -> [f64; 2] {
    let (tail, head) = (model.label_inset_pixels, arrow_head(model)[0] + HEAD_GAP);
    if from < to { [from + tail, to - head] } else { [to + head, from - tail] }
}

/// The smallest drop from an arrow to the next one: the notch of the model, and no less than keeps two heads
/// on one trunk apart.
fn notch(model: &crate::settings::SequenceSettings) -> f64 {
    model.step_notch_pixels.max(arrow_head(model)[1] + 2.0)
}

/// What a box of a step holds.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The line of the step with the head of its arrow: the notch alone keeps it off the lines above it.
    Line,
    /// The label, or anything else that stays drawn: a border or a title of a block.
    Label,
    /// The room of a word that rides with a signal. A word passes and is gone: it keeps only the gap of a label
    /// from what is drawn, not the room of a step.
    Word,
    /// An activation that is over: a label keeps off it, an arrow and a word take no notice.
    Bar,
}

/// A step before it gets its height. Every height counts from its anchor: the line of the arrow, or the upper
/// arm of a hook. The label is one body with its line: it stands at one gap above its arrow, or beside its hook,
/// and whatever pushes the step lower moves both.
struct Step {
    points: Vec<[f64; 2]>,
    /// The leftmost trunk the step touches.
    trunk: f64,
    shape: Option<EdgeLabelShape>,
    label_at: [f64; 2],
    /// What the step draws: the label, the arrow with its head, the hook, the room of the words of its signals.
    boxes: Vec<(Area, Part)>,
    /// From the anchor down to the line the next arrow is counted from: the lower arm of a hook.
    drop: f64,
}

/// What is already drawn among the steps: a box, the room it keeps under itself when that is not the room of
/// what comes next, and what it holds.
type Drawn = (Area, Option<f64>, Part);

/// The highest anchor, not above `start`, at which the boxes keep `gap` away from everything drawn that they
/// overlap from side to side. A box only ever goes down. A line is not measured against a line: the notch
/// between two arrows is their distance. The room of a word keeps `word_gap` at most. A bar moves labels alone.
fn lowest(boxes: &[(Area, Part)], start: f64, gap: f64, word_gap: f64, drawn: &[Drawn]) -> f64 {
    let mut y = start;
    loop {
        let mut moved = false;
        for (own, part) in boxes {
            let counts = |other: &&Drawn| !(*part == Part::Line && other.2 == Part::Line) && (other.2 != Part::Bar || *part == Part::Label);
            for (other, room, _) in drawn.iter().filter(counts) {
                let gap = room.unwrap_or(gap);
                let gap = if *part == Part::Word { gap.min(word_gap) } else { gap };
                if own[0] < other[2] && other[0] < own[2] && y + own[1] < other[3] + gap && other[1] - gap < y + own[3] {
                    y = other[3] + gap - own[1];
                    moved = true;
                }
            }
        }
        if !moved {
            return round(y);
        }
    }
}

/// A line across the whole picture: nothing that comes next rises above it.
fn barrier(y: f64, room: Option<f64>) -> Drawn {
    ([f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY, y], room, Part::Label)
}

/// An arrow of a sequence as the activations read it: the places of its two nodes in the row and its marks.
#[derive(Debug, Clone, Copy)]
pub struct Arrow {
    pub from: usize,
    pub to: usize,
    pub activate: Option<bool>,
    pub deactivate: Option<bool>,
}

/// What opened a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    /// A call that left a node with no bar: the node acts on its own.
    Initiator,
    /// A call that arrived.
    Call,
    /// A call with no later event on its bar: a short bar at the arrow.
    Stub,
    /// A loop marked `activate`: a bar over its hook.
    Loop,
}

/// An activation: a bar on the trunk of the node at the place `node`, from the arrow `first` to the arrow `last`,
/// shifted to the right by its `depth` — 0 for a bar on the trunk itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub node: usize,
    pub depth: usize,
    pub first: usize,
    pub last: usize,
    pub kind: BarKind,
}

/// The activations of a sequence: the bars; for every arrow, the bar its start and its end attach to; and the
/// arrows whose `deactivate` found no bar to close.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Activations {
    pub bars: Vec<Bar>,
    pub ends: Vec<[Option<usize>; 2]>,
    pub unclosed: Vec<usize>,
}

/// The bars as they are found: every bar ever opened, and the live ones of every node, the top one last.
struct Stacks {
    bars: Vec<Bar>,
    /// The bar that made the call a bar was opened by.
    caller: Vec<Option<usize>>,
    /// The call that opened the bar still waits for its reply.
    waiting: Vec<bool>,
    /// The bars the bar has replied to.
    replied: Vec<Vec<usize>>,
    /// The last reply of the bar, and its first event after that reply.
    last_reply: Vec<Option<usize>>,
    after: Vec<Option<usize>>,
    live: Vec<Vec<usize>>,
}

impl Stacks {
    fn top(&self, node: usize) -> Option<usize> {
        self.live[node].last().copied()
    }

    fn is_live(&self, bar: usize) -> bool {
        self.live[self.bars[bar].node].contains(&bar)
    }

    /// A new bar at one arrow; `stays` — it is live from now on.
    fn open(&mut self, node: usize, depth: usize, at: usize, kind: BarKind, caller: Option<usize>, stays: bool) -> usize {
        self.bars.push(Bar { node, depth, first: at, last: at, kind });
        self.caller.push(caller);
        self.waiting.push(caller.is_some());
        self.replied.push(Vec::new());
        self.last_reply.push(None);
        self.after.push(None);
        if stays {
            self.live[node].push(self.bars.len() - 1);
        }
        self.bars.len() - 1
    }

    /// An event of the bar: an arrow it sent, or a reply it received.
    fn event(&mut self, bar: usize, at: usize) {
        self.bars[bar].last = at;
        if self.last_reply[bar].is_some() && self.after[bar].is_none() {
            self.after[bar] = Some(at);
        }
    }

    /// The bar is over, at its last event; so is every live bar it opened: an activation does not outlive its
    /// caller.
    fn end(&mut self, bar: usize) {
        let mut ending = vec![bar];
        while let Some(one) = ending.pop() {
            let node = self.bars[one].node;
            self.live[node].retain(|other| *other != one);
            ending.extend((0..self.bars.len()).filter(|&other| self.caller[other] == Some(one) && self.is_live(other)));
        }
    }

    /// The bars of the node above `bar` are over; `bar` is the top one.
    fn end_above(&mut self, bar: usize) {
        let node = self.bars[bar].node;
        while let Some(top) = self.top(node).filter(|top| *top != bar) {
            self.end(top);
        }
    }

    /// The bar waits for a reply: a live bar it opened has not answered yet.
    fn waits(&self, bar: usize) -> bool {
        (0..self.bars.len()).any(|other| self.caller[other] == Some(bar) && self.waiting[other] && self.is_live(other))
    }

    /// The reply an arrow from `node` to `to` is: the bar of `node` that answers — the nearest to the top, or the
    /// top one alone — the live bar of `to` it answers, up its chain of callers, and the bars of the chain from
    /// the first to the one that bar called. It is a reply when the call down the chain still waits, or when the
    /// bar has replied to that bar of `to` before.
    fn reply(&self, node: usize, to: usize, top_only: bool) -> Option<(usize, usize, Vec<usize>)> {
        for &bar in self.live[node].iter().rev().take(if top_only { 1 } else { usize::MAX }) {
            let mut chain = vec![bar];
            while let Some(caller) = self.caller[chain[chain.len() - 1]] {
                let called = chain[chain.len() - 1];
                if self.bars[caller].node == to && self.is_live(caller) && (self.waiting[called] || self.replied[bar].contains(&caller)) {
                    return Some((bar, caller, chain));
                }
                chain.push(caller);
            }
        }
        None
    }
}

/// The activations of a sequence, from its arrows in their order.
///
/// In the mode `auto` the engine reads every arrow as a call or as a reply. The style of a line is not read.
///
/// * An arrow P → Q is a **reply** when a live bar of P — the nearest such to the top — was opened by a call
///   from a live bar of Q, or by a call of a bar that such a call opened, and so on up the chain of callers; and
///   the call down that chain still waits for its reply, or the bar of P has replied to that bar of Q before.
///   Any other arrow between two nodes is a **call**.
/// * A reply answers the bar of Q, past the bars between the two: they get no reply of their own and wait for
///   none. It opens nothing. It is an event of the bar of P and of the bar of Q; the bars above the two on
///   their trunks are over.
/// * A call that arrives at Q opens a bar on Q. While the top bar of Q waits for a reply to a call of its own,
///   the new bar is nested: one deeper, shifted to the right. A top bar that waits for nothing is over, at its
///   last event, and the new bar takes its depth.
/// * A call that leaves P while P has no bar opens the bar of an initiator on P, from that arrow.
/// * A bar lasts to its last event: the last arrow its node sent, or received as a reply, while the bar was the
///   top one of its node. A bar that has replied stays live: one more reply — of another branch, an answer in
///   parts, with work between them — prolongs it.
/// * A bar that has replied ends at its last reply. What its node sends after that, with the replies it gets,
///   is a new bar of an initiator at the same depth. A bar that never replies runs to its last event.
/// * A bar is over for good when a new call arrives and it waits for nothing; when the bar of its caller is
///   over; when the diagram ends. A bar with one arrow is a stub.
/// * A loop is an event of the top bar of its node and opens nothing: neither a nested bar nor the bar of an
///   initiator.
///
/// The marks of an arrow correct the reading:
///
/// * `activate: true` — the arrow is a call, even where it reads as a reply. On a loop: a bar over the hook, one
///   deeper than the top bar of the node.
/// * `activate: false` — the arrow opens no bar on Q. It stays an event of the bar of P, and a reply stays a reply.
/// * `deactivate: true` — the top bar of P is over at this arrow, for good; the arrow is a reply when that bar
///   reads as one that answers Q. With no bar on P the arrow is listed in `unclosed`.
/// * `deactivate: false` — a reply does not answer: the call it would answer still waits.
///
/// In the mode `marked` the marks alone act: `activate: true` opens a bar on Q, nested on the top bar of Q;
/// `deactivate: true` closes the top bar of P. A bar that nothing closes lasts to the last arrow of its node.
/// In the mode `off` there are no bars.
///
/// An end of an arrow attaches to the deepest bar of its node that is drawn at that arrow.
pub fn activations(arrows: &[Arrow], mode: crate::spec::Activations) -> Activations {
    use crate::spec::Activations as Mode;
    if mode == Mode::Off {
        return Activations { ends: vec![[None, None]; arrows.len()], ..Activations::default() };
    }
    let nodes = arrows.iter().map(|arrow| arrow.from.max(arrow.to) + 1).max().unwrap_or(0);
    let mut stacks = Stacks {
        bars: Vec::new(),
        caller: Vec::new(),
        waiting: Vec::new(),
        replied: Vec::new(),
        last_reply: Vec::new(),
        after: Vec::new(),
        live: vec![Vec::new(); nodes],
    };
    let mut unclosed = Vec::new();
    for (at, arrow) in arrows.iter().enumerate() {
        let Arrow { from, to, activate, deactivate } = *arrow;
        let top = stacks.top(from);
        if deactivate == Some(true) && top.is_none() {
            unclosed.push(at);
        }
        let closes = top.filter(|_| deactivate == Some(true));
        if mode == Mode::Marked || from == to {
            // The marks alone, and a loop in any mode: it is an event of the top bar of its node.
            if let Some(top) = top.filter(|_| mode == Mode::Auto || closes.is_some()) {
                stacks.bars[top].last = at;
            }
            closes.into_iter().for_each(|bar| stacks.end(bar));
            if activate == Some(true) {
                let depth = stacks.top(to).map_or(0, |top| stacks.bars[top].depth + 1);
                let kind = if from == to { BarKind::Loop } else { BarKind::Call };
                stacks.open(to, depth, at, kind, None, from != to);
            }
            continue;
        }
        let reply = match activate {
            Some(true) => None,
            _ => stacks.reply(from, to, closes.is_some()),
        };
        if let Some((bar, caller, chain)) = reply {
            // A reply: an event of the bar that answers and of the bar it answers; both are the top ones now.
            // The bars of the chain wait no longer.
            stacks.end_above(bar);
            stacks.end_above(caller);
            stacks.event(caller, at);
            stacks.bars[bar].last = at;
            stacks.last_reply[bar] = Some(at);
            stacks.after[bar] = None;
            if deactivate != Some(false) {
                chain.into_iter().for_each(|one| stacks.waiting[one] = false);
                stacks.replied[bar].push(caller);
            }
            closes.into_iter().for_each(|bar| stacks.end(bar));
            continue;
        }
        // A call: an event of the top bar of P, or the start of the bar of an initiator.
        let sender = match top {
            Some(top) => top,
            None => stacks.open(from, 0, at, BarKind::Initiator, None, true),
        };
        stacks.event(sender, at);
        closes.into_iter().for_each(|bar| stacks.end(bar));
        if activate == Some(false) {
            continue;
        }
        // The bars of Q that wait for nothing are over; the new bar is nested on the one that waits.
        let mut depth = 0;
        while let Some(top) = stacks.top(to) {
            match stacks.waits(top) {
                true => {
                    depth = stacks.bars[top].depth + 1;
                    break;
                }
                false => {
                    depth = stacks.bars[top].depth;
                    stacks.end(top);
                }
            }
        }
        let caller = Some(sender).filter(|sender| stacks.is_live(*sender));
        stacks.open(to, depth, at, BarKind::Call, caller, true);
    }
    let Stacks { mut bars, live, last_reply, after, .. } = stacks;
    if mode == Mode::Marked {
        // A bar that nothing closed lasts to the last arrow of its node.
        for bar in live.into_iter().flatten() {
            let node = bars[bar].node;
            let last = arrows.iter().rposition(|arrow| arrow.from == node || arrow.to == node);
            bars[bar].last = last.unwrap_or(0).max(bars[bar].first);
        }
    }
    // A bar that has replied ends at its last reply; what its node sent after it is a bar of its own.
    for bar in 0..bars.len() {
        let Some(reply) = last_reply[bar].filter(|reply| *reply < bars[bar].last) else { continue };
        if let Some(first) = after[bar] {
            bars.push(Bar { first, kind: BarKind::Initiator, ..bars[bar].clone() });
        }
        bars[bar].last = reply;
    }
    for bar in bars.iter_mut().filter(|bar| bar.first == bar.last && bar.kind != BarKind::Loop) {
        bar.kind = BarKind::Stub;
    }
    let drawn_at = |node: usize, at: usize| {
        let there = bars.iter().enumerate().filter(|(_, bar)| bar.node == node && bar.first <= at && at <= bar.last);
        there.max_by_key(|(index, bar)| (bar.depth, *index)).map(|(index, _)| index)
    };
    let ends = arrows.iter().enumerate().map(|(at, arrow)| [drawn_at(arrow.from, at), drawn_at(arrow.to, at)]).collect();
    Activations { bars, ends, unclosed }
}

/// The top and the bottom of a bar whose arrows have their heights. A bar goes from its first arrow to its last
/// one, a margin past each: the head of an arrow does not sit on a corner. A stub goes its own length down from
/// its arrow. A bar over a hook holds both its arms.
fn bar_span(bar: &Bar, edges: &[EdgeGeometry], model: &crate::settings::SequenceSettings) -> [f64; 2] {
    let (first, last) = (&edges[bar.first].points, &edges[bar.last].points);
    let bottom = match bar.kind {
        BarKind::Stub => first[0][1] + model.activation_stub_pixels,
        _ => last[last.len() - 1][1] + model.activation_margin_pixels,
    };
    [first[0][1] - model.activation_margin_pixels, bottom]
}

/// What the author is told about the labels of a sequence: a word wider than the room of its label is not cut,
/// and the label runs past the ends of its arrow or, beside a hook, past the next trunk.
pub fn label_warnings(geometry: &GeometryFile, model: &crate::settings::SequenceSettings) -> Vec<String> {
    let inset = model.label_inset_pixels;
    let warning = |edge: &EdgeGeometry| {
        let label = edge.label.as_ref()?;
        let (left, right) = (label.text_box.x, label.text_box.x + label.text_box.width);
        let room = match edge.from == edge.to {
            false => label_room(edge.points[0][0], edge.points[edge.points.len() - 1][0], model),
            true => {
                let next = geometry.trunks.iter().map(|trunk| trunk.from[0]).find(|x| *x > edge.points[0][0])?;
                [left, next - inset]
            }
        };
        (left < room[0] - EPSILON || right > room[1] + EPSILON).then(|| {
            format!(
                "relation {}: the label is {} px wide and its arrow has room for {} px: a word is not cut — shorten the longest word",
                edge.id,
                label.text_box.width.round(),
                (room[1] - room[0]).round()
            )
        })
    };
    geometry.edges.iter().filter_map(warning).collect()
}

/// The arrows of a spec for its activations.
pub(crate) fn arrows_of(spec: &DiagramSpec) -> Vec<Arrow> {
    let place = |id: &str| spec.nodes.iter().position(|node| node.id == id).expect("the spec is checked");
    let arrow = |relation: &crate::spec::SpecRelation| Arrow {
        from: place(&relation.from),
        to: place(&relation.to),
        activate: relation.activate,
        deactivate: relation.deactivate,
    };
    spec.relations.iter().map(arrow).collect()
}

/// What the author is told about the marks of a sequence: a `deactivate` with nothing to close.
pub fn activation_warnings(spec: &DiagramSpec) -> Vec<String> {
    let unclosed = activations(&arrows_of(spec), spec.style.activations).unclosed;
    let warning = |at: usize| {
        format!(
            "relation {}: deactivate — {} has no activation to close at this arrow",
            spec.relation_id(at),
            spec.relations[at].from
        )
    };
    unclosed.into_iter().map(warning).collect()
}

pub fn build_sequence(
    spec: &DiagramSpec,
    spec_hash: &str,
    sizes: &RailSizes,
    settings: &Settings,
) -> Result<GeometryFile, String> {
    let (render, model) = (&settings.render, &settings.sequence);
    check_types(spec, render)?;
    let spec = &*without_children(spec);
    // The row: one width, tops on one line. Its content makes a node as tall as it needs. A frame takes its
    // paddings from the gap beside its first and last node; the row stands lower by the tallest top padding.
    let margin = render.canvas_margin_pixels;
    let rail = sizes.rail_pixels;
    let width = sizes.node_width_pixels;
    let slot = sizes.node_height as f64 * rail;
    let row_frames = row_frames(spec, sizes);
    let pad = |place: usize, left: bool| {
        let pads = row_frames.iter().filter_map(|frame| match left {
            true => (frame.first == place).then_some(frame.offsets.left),
            false => (frame.last == place).then_some(frame.offsets.right),
        });
        pads.fold(0.0, f64::max) * rail
    };
    let top = margin + row_frames.iter().map(|frame| frame.offsets.top * rail).fold(0.0, f64::max);
    // The tops of the boxes stand on one line, and so do the names of the boxes that hold more than texts: a name
    // over tags keeps to the top, as a name over a table does.
    let slot_rails = (slot / BOX_RAIL).round() as i32;
    let contents: Vec<ContentLayout> = spec
        .nodes
        .iter()
        .map(|node| {
            let blocks = content::node_blocks(node, &spec.tags, slot, sizes.name_fit, sizes.content);
            // A shape keeps its padding above and under the content: the box is as tall as both.
            let padding = node.shape.as_ref().filter(|shape| !shape.text.is_figure()).map_or([0.0; 2], |shape| [shape.padding[0], shape.padding[2]]);
            content::padded_layout(&blocks, width, slot, sizes.row_gap as f64 * rail, BOX_RAIL, slot_rails, &settings.sizes, padding).first_at_top()
        })
        .collect();
    // The plates of the row stand on one line too: every box that carries tags is as tall as the tallest of them.
    let tagged = |node: &SpecNode| !content::node_tags(node, &spec.tags).is_empty();
    let tagged_height = spec.nodes.iter().zip(&contents).filter(|(node, _)| tagged(node)).map(|(_, content)| content.box_height).max();
    let mut x = margin + pad(0, true);
    let mut nodes: Vec<NodeGeometry> = Vec::with_capacity(spec.nodes.len());
    for (index, (node, content)) in spec.nodes.iter().zip(contents).enumerate() {
        if index > 0 {
            // Frame borders between two neighbours: their paddings and the room that keeps a border off a
            // foreign node or another border.
            let borders = pad(index - 1, false) + pad(index, true);
            let gap = if borders > 0.0 { borders + sizes.frame_clearance * rail } else { 0.0 };
            x += width + gap.max(model.node_gap_pixels);
        }
        let content = match tagged_height {
            Some(tallest) if tagged(node) => content.stretched(tallest),
            _ => content,
        };
        let height = content.box_height as f64 * BOX_RAIL;
        nodes.push(node_geometry(node, &spec.tags, [round(x), top, width, height], [slot, slot], sizes.name_fit, &content, &sizes.content));
    }
    // A frame goes around its nodes only, not down their trunks.
    let mut frames: Vec<FrameGeometry> = row_frames
        .iter()
        .map(|frame| {
            let (container, offsets) = (&spec.containers[frame.container], &frame.offsets);
            let members = &nodes[frame.first..=frame.last];
            let bottom = members.iter().map(|node| node.y + node.height).fold(0.0, f64::max);
            let (x, y) = (round(members[0].x - offsets.left * rail), round(top - offsets.top * rail));
            let place = [x, y, round(nodes[frame.last].x + width + offsets.right * rail - x), round(bottom + offsets.bottom * rail - y)];
            let title = TextBoxGeometry {
                x: round(x + offsets.title_dx * rail),
                y: round(y + offsets.title_dy * rail),
                width: round(offsets.title_width * rail),
                height: round(offsets.title_height * rail),
                size: text::FRAME_TITLE_FONT,
            };
            container_frame(container, frame.nesting_height, place, title, Vec::new(), model)
        })
        .collect();
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));
    let trunk_x: Vec<f64> = nodes.iter().map(|node| round(node.x + node.width / 2.0)).collect();
    let place = |id: &str| spec.nodes.iter().position(|node| node.id == id).expect("the spec is checked");
    let signals = spec.style.animation == Switch::On;

    // The steps, first from side to side: the arrow, the label and the boxes of each, counted from its anchor.
    let [_, head_height] = arrow_head(model);
    let word_room = model.label_gap_pixels + model.reply_word_room_pixels;
    let worded = |words: &Option<SignalWords>| signals && words.as_ref().is_some_and(|words| words.words().iter().any(|word| !word.is_empty()));
    // The activations are known from the order of the arrows alone. An arrow ends at the edge of the bar it
    // attaches to, on the side it comes from, and on the axis of a trunk with no bar there. A label keeps off
    // the bars: beside those drawn at its arrow, below those that are over.
    let active = activations(&arrows_of(spec), spec.style.activations);
    let bar_width = model.activation_width_pixels;
    let bar_edge = |bar: Option<usize>, right: bool| {
        bar.map_or(0.0, |bar| (active.bars[bar].depth as f64 + if right { 1.0 } else { -1.0 }) * bar_width / 2.0)
    };
    // How far the bars of a node drawn at an arrow reach from its trunk, to the left and to the right.
    let bar_reach = |node: usize, at: usize| {
        let drawn = active.bars.iter().filter(|bar| bar.node == node && bar.first <= at && at <= bar.last);
        drawn.fold([0.0, 0.0], |[left, right]: [f64; 2], bar| {
            [left.min((bar.depth as f64 - 1.0) * bar_width / 2.0), right.max((bar.depth as f64 + 1.0) * bar_width / 2.0)]
        })
    };
    let inset = model.label_inset_pixels;
    let mut steps: Vec<Step> = Vec::with_capacity(spec.relations.len());
    for (index, relation) in spec.relations.iter().enumerate() {
        let (from, to) = (place(&relation.from), place(&relation.to));
        let [from_bar, to_bar] = active.ends[index];
        // A label takes as many lines as its room asks for.
        let shapes =
            text::edge_label_shapes(relation.label.as_deref(), relation.technology.as_deref(), true, model.label_font_pixels, usize::MAX);
        steps.push(if from == to {
            // A loop: out of the trunk to the right, down, back into the trunk. Its label stands to the right of
            // the hook, in the room before the next trunk; the hook and the label share one middle line.
            let reach = model.loop_width_pixels;
            // The hook leaves the right edge of the bar of its node and comes back to it, and reaches as far from
            // that edge as from a bare trunk: its label stands farther right with it.
            let x = trunk_x[from];
            let edge = x + bar_edge(to_bar, true);
            let (out, left) = (edge + reach, edge + reach + model.loop_label_gap_pixels);
            // The label keeps off the next trunk and its bar.
            let room = match trunk_x.get(from + 1) {
                Some(next) => next + bar_reach(from + 1, index)[0] - inset - left,
                None => model.loop_last_room_pixels,
            };
            let shape = text::label_for(&shapes, room).cloned();
            let (label_width, label_height) = shape.as_ref().map_or((0.0, 0.0), |shape| (shape.width, shape.height));
            let height = model.loop_height_pixels;
            // The words of the signals of a hook ride above its upper arm and under its lower one.
            let mut boxes = vec![([x, -1.0, out + 1.0, height + head_height / 2.0], Part::Line)];
            if worded(&relation.signal) || worded(&relation.reply) {
                boxes.push(([x, -word_room, out + 1.0, height + word_room], Part::Word));
            }
            let label_top = (height - label_height) / 2.0;
            boxes.extend(shape.as_ref().map(|_| ([left, label_top, left + label_width, label_top + label_height], Part::Label)));
            Step { points: vec![[edge, 0.0], [out, 0.0], [out, height], [edge, height]], trunk: x, shape, label_at: [left, label_top], boxes, drop: height }
        } else {
            // A step: the arrow from trunk to trunk, over the trunks between them; the label above it, at the
            // gap of a label, within the two ends of the arrow and between two trunks where it can. The word of a signal
            // rides under the line. In a round the word of a reply rides there too, in the turn after: the
            // label stays at its arrow. Without the round both words are on their way at once, the word of a
            // reply above the line as in other diagrams, and the label of such a step stands higher by its room.
            let (start, end) = (trunk_x[from], trunk_x[to]);
            let (near, far) = (start.min(end), start.max(end));
            let ends = [start + bar_edge(from_bar, end > start), end + bar_edge(to_bar, start > end)];
            let whole = label_room(ends[0], ends[1], model);
            // The gaps between the trunks under the arrow, from the source on: each an inset from its two trunks
            // and their bars, and the one at the head as much shorter as the head asks.
            let span = [ends[0].min(ends[1]) + inset, ends[0].max(ends[1]) - inset];
            let mut gaps: Vec<([f64; 2], f64)> = (from.min(to)..from.max(to))
                .map(|left| {
                    let (after, before) = (bar_reach(left, index)[1], bar_reach(left + 1, index)[0]);
                    let gap = [(trunk_x[left] + after + inset).max(span[0]), (trunk_x[left + 1] + before - inset).min(span[1])];
                    ([gap[0].max(whole[0]), gap[1].min(whole[1])], (gap[0] + gap[1]) / 2.0)
                })
                .collect();
            if end < start {
                gaps.reverse();
            }
            let placed = (!shapes.is_empty()).then(|| place_label(&shapes, whole, (ends[0] + ends[1]) / 2.0, &gaps));
            let left = placed.as_ref().map_or(0.0, |placed| placed.1.max(2.0));
            let shape = placed.map(|placed| placed.0);
            let (label_width, label_height) = shape.as_ref().map_or((0.0, 0.0), |shape| (shape.width, shape.height));
            // The signals run one after another: the word of a reply rides under the line, as the word of a signal.
            let label_gap = model.label_gap_pixels;
            let mut boxes = vec![([near, -head_height / 2.0, far, head_height / 2.0], Part::Line)];
            if worded(&relation.reply) || worded(&relation.signal) {
                boxes.push(([near, 0.0, far, word_room], Part::Word));
            }
            boxes.extend(shape.as_ref().map(|_| ([left, -label_gap - label_height, left + label_width, -label_gap], Part::Label)));
            Step { points: vec![[ends[0], 0.0], [ends[1], 0.0]], trunk: near, shape, label_at: [left, -label_gap - label_height], boxes, drop: 0.0 }
        });
    }
    let reaches: Vec<[f64; 3]> = steps
        .iter()
        .map(|step| {
            let trunk = step.trunk;
            let sides = step.boxes.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |all, (one, _)| [all[0].min(one[0]), all[1].max(one[2])]);
            [sides[0].min(trunk), sides[1], trunk]
        })
        .collect();
    let mut blocks = blocks(spec);
    let bars_right = |trunk: f64, at: usize| trunk + trunk_x.iter().position(|&x| x == trunk).map_or(0.0, |node| bar_reach(node, at)[1]);
    let sides = block_sides(spec, &blocks, &reaches, bars_right, model);

    // Then top to bottom. An arrow stands one notch below the arrow before it: the order of the arrows is the
    // order of the steps. It goes lower only when one of its boxes would meet something drawn above it, in its
    // own stretch from side to side: the label of a step may stand beside the arrows of other trunks. With the
    // rise off a step lies wholly below the step before.
    let row_bottom = nodes.iter().map(|node| node.y + node.height).chain(frames.iter().map(|frame| frame.y + frame.height)).fold(0.0, f64::max);
    let mut drawn: Vec<Drawn> = vec![barrier(row_bottom, Some(model.row_bottom_pixels))];
    let mut last = row_bottom;
    // The lowest point of what every step draws and of the rooms of its words. What comes under the steps — the
    // bottom border of a block, the end of the trunks — keeps its own padding from the first and the gap of a
    // word from the second.
    let word_gap = model.label_gap_pixels;
    let under = |lows: &[[f64; 2]], padding: f64| lows.iter().map(|[drawn, word]| (drawn + padding).max(word + word_gap)).fold(0.0, f64::max);
    let mut lows: Vec<[f64; 2]> = Vec::with_capacity(steps.len());
    let mut edges = Vec::with_capacity(spec.relations.len());
    for (index, (relation, step)) in spec.relations.iter().zip(steps).enumerate() {
        // A block that starts here: its top border and its title, below what precedes it on its trunks and below
        // the arrow before. The block inside it starts under its title.
        for at in 0..blocks.len() {
            if blocks[at].first != index {
                continue;
            }
            let [left, right, title_x] = sides[at];
            let title = block_title(spec, &blocks[at], title_x, 0.0).area();
            let border = [([left, 0.0, right, 0.0], Part::Label), (title, Part::Label)];
            let top = lowest(&border, last + model.block_top_pixels, model.block_top_pixels, word_gap, &drawn);
            blocks[at].top = top;
            drawn.push(([left, top, right, top], None, Part::Label));
            drawn.push(([title[0], top + title[1], title[2], top + title[3]], Some(model.block_title_pixels), Part::Label));
        }
        let y = lowest(&step.boxes, last + notch(model), model.step_top_pixels, word_gap, &drawn);
        last = y + step.drop;
        let low = |word: bool| step.boxes.iter().filter(|(_, part)| (*part == Part::Word) == word).map(|(rect, _)| y + rect[3]).fold(last, f64::max);
        // The room of a word asks for its own small gap under it, whatever is drawn there.
        let room = |part: &Part| (*part == Part::Word).then_some(word_gap);
        drawn.extend(step.boxes.iter().map(|(rect, part)| ([rect[0], y + rect[1], rect[2], y + rect[3]], room(part), *part)));
        lows.push([low(false), low(true)]);
        let label = step.shape.as_ref().map(|shape| EdgeLabelGeometry {
            step_badge: shape.lines.first().is_some_and(|line| text::step_number(line).is_some()),
            stands_for: Vec::new(),
            text: shape.lines.join("\n"),
            technology: shape.technology.clone(),
            text_box: TextBoxGeometry {
                x: round(step.label_at[0]),
                y: round(y + step.label_at[1]),
                width: round(shape.width),
                height: shape.height,
                size: model.label_font_pixels,
            },
        });
        edges.push(EdgeGeometry {
            id: spec.relation_id(index),
            lineage: relation.lineage.clone(),
            from: relation.from.clone(),
            to: relation.to.clone(),
            variant: "default".to_string(),
            line: crate::looks::relation_line(spec, index, &render.node_types),
            points: step.points.iter().map(|point| [point[0], y + point[1]]).collect(),
            label,
            href: relation.href.clone(),
            primary: relation.is_primary(),
            signal: relation.signal.clone(),
            reply: relation.reply.clone(),
            hint: None,
            kind: crate::looks::relation_kind(spec, index, &render.node_types),
            lane: 0.0,
            fan: None,
            crossed: Default::default(),
        });
        // The bars that end here: the labels to come keep off them.
        for bar in active.bars.iter().filter(|bar| bar.last == index) {
            let [top, bottom] = bar_span(bar, &edges, model);
            let x = trunk_x[bar.node] + (bar.depth as f64 - 1.0) * bar_width / 2.0;
            drawn.push(([x, top, x + bar_width, bottom], Some(model.label_gap_pixels), Part::Bar));
        }
        // A block that ends here: its bottom border under everything its steps draw and under the blocks inside
        // it. The frame is drawn from now on, wider by the room of a step at each side: what follows and
        // overlaps it from side to side lies below its bottom border, and a label clear of it stands beside it.
        // An arrow that follows is below the last arrow of the block, so no step outside a block lies in it.
        for at in (0..blocks.len()).rev() {
            if blocks[at].last != index {
                continue;
            }
            let (first, last) = (blocks[at].first, blocks[at].last);
            let inside = blocks[at + 1..].iter().filter(|inner| inner.last <= last).map(|inner| inner.bottom + model.block_bottom_pixels);
            let bottom = round(inside.fold(under(&lows[first..=last], model.block_bottom_pixels), f64::max));
            blocks[at].bottom = bottom;
            let ([left, right, _], beside) = (sides[at], model.step_top_pixels);
            drawn.push(([left - beside, blocks[at].top, right + beside, bottom], None, Part::Label));
        }
    }
    // The frames of the blocks join the frames of the nodes, outer frames before nested ones.
    frames.extend(block_frames(spec, &blocks, &sides, &edges, model));
    frames.sort_by_key(|frame| std::cmp::Reverse(frame.depth));

    // Every trunk goes from the bottom of its node to the same line below everything the steps draw.
    let floor = blocks.iter().map(|block| block.bottom).fold(row_bottom, f64::max) + model.trunk_tail_pixels;
    let end = round(floor.max(under(&lows, model.trunk_tail_pixels)));
    let trunks: Vec<TrunkGeometry> = nodes
        .iter()
        .zip(&trunk_x)
        .map(|(node, &x)| {
            // A shaped participant's trunk leaves its outline: from the middle of the bottom of its box up to the
            // outline, as a line is drawn on to it.
            let bottom = [x, node.y + node.height];
            let from = node
                .outline_body(settings.render.outline_flatness_pixels)
                .and_then(|body| crate::shapes::first_hit(&body, bottom, [0.0, -1.0]))
                .map_or(bottom, |hit| [x, round(hit[1])]);
            TrunkGeometry { node: node.id.clone(), from, to: [x, end] }
        })
        .collect();
    let bars: Vec<BarGeometry> = active
        .bars
        .iter()
        .map(|bar| {
            let [top, bottom] = bar_span(bar, &edges, model);
            BarGeometry {
                node: nodes[bar.node].id.clone(),
                depth: bar.depth,
                x: round(trunk_x[bar.node] + (bar.depth as f64 - 1.0) * bar_width / 2.0),
                y: round(top),
                width: bar_width,
                height: round(bottom - top),
            }
        })
        .collect();
    let mut geometry = finish_geometry(spec, spec_hash, nodes, frames, edges, trunks, render, &settings.tags, Vec::new(), [0.0, 0.0])?;
    geometry.activations = bars;
    Ok(geometry)
}

/// The sizes of a sequence: those of every diagram, with the smallest node width of its own and with names that
/// wrap or shrink before the nodes widen: the nodes stand in one row, and a narrow row is worth a name of two
/// lines.
pub fn sequence_sizes(spec: &DiagramSpec, settings: &Settings) -> RailSizes {
    let model = &settings.sequence;
    let mut sizes = settings.sizes.clone();
    sizes.node_width_min_pixels = model.node_width_min_pixels;
    // A box of a sequence is as tall as its content: its slot never grows.
    sizes.slot_growth_steps_max = 0;
    RailSizes::with_names(&without_children(spec), &sizes, &settings.tags, &settings.grid, text::NameFit { lines: model.node_name_lines, smallest_font: model.node_name_font_min_pixels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::meets;
    use crate::spec::LineStyle;
    use crate::spec::tests::spec_from_json;

    fn sequence(relations: &str) -> GeometryFile {
        let settings = Settings::for_tests();
        let spec = spec_from_json(&format!(
            r#"{{"kind":"sequence","nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B","type":"database"}},{{"id":"c","name":"C"}}],"relations":[{relations}]}}"#
        ));
        build_sequence(&spec, "hash", &sequence_sizes(&spec, &settings), &settings).unwrap()
    }

    #[test]
    fn nodes_stand_in_a_row_with_a_trunk_under_the_centre_of_each() {
        let geometry = sequence(r#"{"from":"c","to":"a","label":"back"}"#);
        let ids: Vec<&str> = geometry.nodes.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        let gap = Settings::for_tests().sequence.node_gap_pixels;
        for pair in geometry.nodes.windows(2) {
            assert_eq!(pair[0].y, pair[1].y);
            assert_eq!(pair[1].x, pair[0].x + pair[0].width + gap);
        }
        assert_eq!(geometry.trunks.len(), 3);
        for (node, trunk) in geometry.nodes.iter().zip(&geometry.trunks) {
            assert_eq!(trunk.node, node.id);
            assert_eq!(trunk.from, [node.x + node.width / 2.0, node.y + node.height]);
            assert_eq!(trunk.to[0], trunk.from[0]);
        }
        // The step runs leftwards from the trunk of `c` to the trunk of `a`, above the end of the trunks and
        // inside the picture; the legend lies under the trunks.
        let points = &geometry.edges[0].points;
        assert_eq!(points.len(), 2);
        // Each end stands on the edge of the bar of its node, on the side of the other node.
        let half = Settings::for_tests().sequence.activation_width_pixels / 2.0;
        assert_eq!([points[0][0], points[1][0]], [geometry.trunks[2].from[0] - half, geometry.trunks[0].from[0] + half]);
        assert!(points[0][1] < geometry.trunks[0].to[1]);
        assert!(geometry.legend.unwrap().title_y > geometry.trunks[0].to[1]);
        assert!(geometry.view_box[1] > geometry.trunks[0].to[1]);
    }

    /// Tags stand in the boxes as on a node of any diagram: on the bottom of the box drawn, one bottom room above
    /// its edge. Each box is as tall as its content, the tops on one line, the names of the boxes with content on
    /// one line too, and the first step under the tallest box. Children are not drawn, and leave the box as tall
    /// as it is without them.
    #[test]
    fn tags_stand_on_the_bottom_of_their_boxes_and_children_are_left_out() {
        let settings = Settings::for_tests();
        let tags = r#""tags":[{"id":"out","label":"off-station"},{"id":"cr","label":"handles credits"},{"id":"w","label":"every watch"}]"#;
        let drawn = |extra: &str| {
            let spec = spec_from_json(&format!(
                r#"{{"kind":"sequence",{tags},"nodes":[{{"id":"a","name":"Prospector","tags":["out"]}},{{"id":"b","name":"Relay","description":"takes claims","tags":["out","cr","w"]}},{{"id":"c","name":"Office"{extra}}},{{"id":"d","name":"Lab"}}],"relations":[{{"from":"a","to":"b","label":"files"}}]}}"#
            ));
            (build_sequence(&spec, "hash", &sequence_sizes(&spec, &settings), &settings).unwrap(), field_warnings(&spec))
        };
        let (geometry, warnings) = drawn("");
        assert!(warnings.is_empty());
        let bottom = settings.sizes.content_bottom_pixels;
        for node in geometry.nodes.iter().filter(|node| node.tags.is_some()) {
            let plates = &node.tags.as_ref().unwrap().plates;
            let low = plates.iter().map(|plate| plate.y + plate.height).fold(0.0, f64::max);
            assert_eq!(low, node.y + node.height - bottom, "{}: the plates stand on the bottom room", node.id);
            assert!(plates.iter().all(|plate| plate.x >= node.x && plate.x + plate.width <= node.x + node.width));
        }
        let [a, b, _, d] = [0, 1, 2, 3].map(|index| &geometry.nodes[index]);
        assert!(geometry.nodes.iter().all(|node| node.y == a.y));
        // Every box with tags is as tall as the tallest of them, so their plates end on one line; a box without
        // tags keeps its own height.
        assert!(b.height > d.height && a.height == b.height, "the tagged boxes take the height of three lines of plates");
        let low = |node: &NodeGeometry| node.tags.as_ref().unwrap().plates.iter().map(|plate| plate.y + plate.height).fold(0.0, f64::max);
        assert_eq!(low(a), low(b), "the last plates of the row stand on one line");
        // The name of a box of one slot keeps to the top: its texts stand in their own height, not in the room
        // over the plates.
        let (texts, plates) = (a.tags.as_ref().unwrap().top_height, a.tags.as_ref().unwrap().plates[0].y - a.y);
        assert!(texts < plates - settings.sizes.content_gap_pixels, "{texts} {plates}");
        let first = geometry.edges[0].points[0][1];
        assert!(first > b.y + b.height, "the first step stands under the tallest box");
        let (with_children, warnings) = drawn(r#","children":[{"name":"Fee clerk"},{"name":"Survey checker"}]"#);
        assert_eq!(warnings, ["node c: a sequence does not draw children"]);
        assert!(with_children.nodes[2].children.is_none());
        let json = |nodes: &[NodeGeometry]| serde_json::to_string(nodes).unwrap();
        assert_eq!(json(&with_children.nodes), json(&geometry.nodes), "children change nothing in a sequence");
        // The legend of a sequence answers the pointer as an architecture's does.
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        assert!(svg.contains("svg[data-kind-focus]") && svg.contains("svg[data-tag-focus]"));
    }

    /// What a step draws, as the placement counts it: its label and its arrow or its hook, with the head.
    /// The line comes last.
    fn boxes(edge: &EdgeGeometry, model: &crate::settings::SequenceSettings) -> Vec<Area> {
        let half = arrow_head(model)[1] / 2.0;
        let xs = || edge.points.iter().map(|point| point[0]);
        let ys = || edge.points.iter().map(|point| point[1]);
        // The head of a hook is on its lower arm.
        let above = if edge.from == edge.to { 1.0 } else { half };
        let line = [xs().fold(f64::INFINITY, f64::min), ys().fold(f64::INFINITY, f64::min) - above, xs().fold(0.0, f64::max), ys().fold(0.0, f64::max) + half];
        edge.label.iter().map(|label| label.text_box.area()).chain([line]).collect()
    }

    #[test]
    fn an_arrow_stands_a_notch_below_the_arrow_before_and_lower_only_for_what_is_drawn_above_it() {
        let long = "a label long enough to wrap onto the second line and then onto the third line of the step";
        let relations = format!(
            r#"{{"from":"a","to":"b","label":"short"}},{{"from":"b","to":"c","label":"beside"}},{{"from":"b","to":"c"}},{{"from":"b","to":"a","label":"{long}","technology":"gRPC"}},{{"from":"b","to":"b","label":"thinks"}},{{"from":"a","to":"c","label":"over"}},{{"from":"c","to":"b","label":"back"}}"#
        );
        let geometry = sequence(&relations);
        let model = Settings::for_tests().sequence;
        let step = notch(&model);
        assert!(step >= model.step_notch_pixels && step >= arrow_head(&model)[1]);
        let ys: Vec<[f64; 2]> = geometry.edges.iter().map(|edge| [edge.points[0][1], edge.points[edge.points.len() - 1][1]]).collect();
        // The arrows keep the order of the steps: each one a notch at least below the one before, a hook
        // counted from its lower arm.
        assert!(ys.windows(2).all(|pair| pair[1][0] >= pair[0][1] + step), "{ys:?}");
        // Nothing is drawn above the second and the third step between their trunks: they stand on the plain
        // ladder, and the label of the second one stands beside the first arrow, not below it.
        assert_eq!([ys[1][0] - ys[0][0], ys[2][0] - ys[1][0]], [step, step]);
        assert!(geometry.edges[1].label.as_ref().unwrap().text_box.y < ys[0][0]);
        // The fourth step runs under the first one: its wrapped label with a technology pushes it lower, clear
        // of the first arrow. The step over all the trunks lies below everything; its label stands between two
        // trunks, in the gap on the side of its source, and crosses none.
        let wrapped = &geometry.edges[3].label.as_ref().unwrap();
        assert!(wrapped.text.lines().count() > 1 && wrapped.technology.as_deref() == Some("[gRPC]"));
        assert!(ys[3][0] - ys[2][0] > step && wrapped.text_box.y >= ys[0][0] + model.step_top_pixels);
        let over = &geometry.edges[5].label.as_ref().unwrap().text_box;
        assert!(geometry.trunks[0].from[0] < over.x && over.x + over.width < geometry.trunks[1].from[0]);
        assert_eq!(over.y + over.height + model.label_gap_pixels, ys[5][0]);
        // No box of a step meets a box of an earlier step, and each keeps the room of a step from those it
        // lies under; all lie under the row of nodes.
        let row = geometry.nodes[0].y + geometry.nodes[0].height;
        for (index, edge) in geometry.edges.iter().enumerate() {
            let own_boxes = boxes(edge, &model);
            for (place, own) in own_boxes.iter().copied().enumerate() {
                assert!(own[1] >= row + model.row_bottom_pixels, "{}", edge.id);
                for earlier in &geometry.edges[..index] {
                    let others = boxes(earlier, &model);
                    for (at, other) in others.iter().copied().enumerate() {
                        // Two lines: the notch is their distance.
                        if place + 1 == own_boxes.len() && at + 1 == others.len() {
                            continue;
                        }
                        let apart = [other[0], other[1] - model.step_top_pixels + 0.01, other[2], other[3] + model.step_top_pixels - 0.01];
                        assert!(!meets(&own, &apart, 0.0), "{} on {}: {own:?} {other:?}", edge.id, earlier.id);
                    }
                }
            }
        }
    }

    #[test]
    fn a_sequence_has_narrower_nodes_and_its_own_fonts() {
        let settings = Settings::for_tests();
        let spec = spec_from_json(r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}],"relations":[{"from":"a","to":"b","label":"asks for it","hint":"A hint.\n\nTwo <b>words</b>."}]}"#);
        let geometry = build_sequence(&spec, "hash", &sequence_sizes(&spec, &settings), &settings).unwrap();
        // Short texts: the smallest width of a sequence, below that of other diagrams.
        assert_eq!(geometry.nodes[0].width, settings.sequence.node_width_min_pixels);
        assert!(geometry.nodes[0].width < RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid).node_width_pixels);
        // The label is measured and drawn in the font of the model.
        let label = &geometry.edges[0].label.as_ref().unwrap().text_box;
        let font = settings.sequence.label_font_pixels;
        assert!(label.size == font && (label.width - text::edge_label_width("asks for it", font)).abs() < 0.01);
        assert!(label.width > text::edge_label_width("asks for it", text::EDGE_LABEL_FONT));
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // The picture carries the hint on the rail of the step, its paragraphs as HTML, underlines its
        // label and holds one block for the script to fill.
        assert!(svg.contains(r#"data-hint="&lt;p&gt;A hint.&lt;/p&gt;&lt;p&gt;Two &lt;b&gt;words&lt;/b&gt;.&lt;/p&gt;""#), "{svg}");
        assert!(svg.contains(r#"class="genetic-hint-underline""#) && svg.matches("<foreignObject").count() == 1 && !svg.contains("__HINT_DELAY__"));
        // A picture without a hint carries nothing of the hints.
        let plain = spec_from_json(r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"}],"relations":[{"from":"a","to":"b","label":"asks for it"}]}"#);
        let plain = build_sequence(&plain, "hash", &sequence_sizes(&plain, &settings), &settings).unwrap();
        assert!(!crate::drawing::svg::render_svg(&plain, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence).contains("genetic-hint"));
    }

    #[test]
    fn a_shadow_under_the_nodes_comes_only_when_the_style_asks_for_it() {
        let spec = |style: &str| format!(r#"{{"kind":"sequence",{style}"nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B"}}],"relations":[{{"from":"a","to":"b"}}]}}"#);
        let settings = Settings::for_tests();
        let svg = |spec: &str| crate::drawing::svg::render_svg(&drawn(spec), &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // Off by default: neither the filter nor the element that casts the shadow.
        let plain = svg(&spec(""));
        assert!(!plain.contains(r#"id="node-shadow""#) && !plain.contains(r#"class="node-shadow""#));
        // On: one filter of the two layers of the model, and the silhouette of every node first in its group, under its trunk.
        let shadowed = svg(&spec(r#""style":{"shadow":"on"},"#));
        assert!(shadowed.contains(r#"<filter id="node-shadow""#) && shadowed.matches(r#"class="node-shadow-paint""#).count() == 2, "{shadowed}");
        for id in ["a", "b"] {
            let group = &shadowed[shadowed.find(&format!(r#"data-node-id="{id}""#)).unwrap()..];
            let first = &group[group.find('\n').unwrap()..];
            assert!(first.trim_start().starts_with("<rect ") && first.find(r#"class="node-shadow""#).unwrap() < first.find("data-trunk-of").unwrap(), "{first}");
        }
    }

    #[test]
    fn a_lit_face_comes_only_when_the_style_asks_for_it() {
        let spec = |style: &str| format!(r#"{{"kind":"sequence",{style}"nodes":[{{"id":"a","name":"A","type":"backend"}},{{"id":"b","name":"B","type":"backend"}},{{"id":"c","name":"C","type":"database"}}],"relations":[{{"from":"a","to":"b"}}]}}"#);
        let settings = Settings::for_tests();
        let svg = |spec: &str| crate::drawing::svg::render_svg(&drawn(spec), &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // Plain by default: no gradient, no wash, no rule of the lit face.
        let plain = svg(&spec(""));
        assert!(!plain.contains("lit-"), "{plain}");
        // Lit: one gradient for each colour of the nodes, and over every face — after its border, before its texts —
        // the wash and the line.
        let lit = svg(&spec(r#""style":{"face":"lit"},"#));
        assert_eq!(lit.matches("<linearGradient id=\"lit-").count(), 2, "{lit}");
        assert!(lit.contains(r#"<linearGradient id="lit-backend" class="s-backend""#) && lit.contains(r#"<linearGradient id="lit-database" class="s-database""#));
        assert!(lit.contains(".lit-shade{"), "{lit}");
        for (id, tone) in [("a", "backend"), ("b", "backend"), ("c", "database")] {
            let group = &lit[lit.find(&format!(r#"data-node-id="{id}""#)).unwrap()..];
            let group = &group[..group.find("\n  </g>").unwrap()];
            let wash = group.find(&format!(r#"fill="url(#lit-{tone})" class="lit"/><path d="M"#)).unwrap();
            assert!(group.find(&format!(r#"class="c-{tone}" stroke-width"#)).unwrap() < wash && wash < group.find("<text").unwrap(), "{group}");
            assert!(group.contains(r#"class="lit-line""#), "{group}");
        }
    }

    #[test]
    fn a_volume_lies_under_the_face_and_the_trunk_starts_under_it() {
        let spec = |volumes: [&str; 3]| {
            let node = |id: &str, kind: &str, volume: &str| format!(r#"{{"id":"{id}","name":"{id}","type":"{kind}","style":{{"volume":"{volume}"}}}}"#);
            format!(
                r#"{{"kind":"sequence","style":{{"shadow":"on"}},"nodes":[{},{},{}],"relations":[{{"from":"a","to":"b"}},{{"from":"b","to":"c"}}]}}"#,
                node("a", "backend", volumes[0]),
                node("b", "backend", volumes[1]),
                node("c", "database", volumes[2])
            )
        };
        let settings = Settings::for_tests();
        let svg = |spec: &str| crate::drawing::svg::render_svg(&drawn(spec), &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // Flat by default: no tones, no gradient, no class of the volume.
        let flat = svg(&spec(["flat"; 3]));
        assert!(!flat.contains("v-edge") && !flat.contains("v-card") && !flat.contains("-rim") && !flat.contains("-near"), "{flat}");
        let geometry = drawn(&spec(["thick", "thin", "stack"]));
        let volume = svg(&spec(["thick", "thin", "stack"]));
        let group = |id: &str| {
            let start = volume.find(&format!(r#"<g id="node-{id}""#)).unwrap();
            volume[start..start + volume[start..].find("\n  </g>").unwrap()].to_string()
        };
        let [thin, thick] = settings.render.node_volume_depths;
        let step = settings.render.node_stack_step;
        let node = &geometry.nodes[0];
        let (right, bottom) = (node.x + node.width, node.y + node.height);
        // A thick tile: from the right side where its corner starts, down by the depth, round the corners and
        // along the bottom, up the left side — one path in the gradient of its type and width, outlined in the
        // type stroke, after the shadow and the trunk and before the face.
        let a = group("a");
        let tile = format!(r#"<path d="M{right} {}v{thick}c0 7.68-1.92 9.6-9.6 9.6h"#, bottom - 9.6);
        let at = a.find(&tile).unwrap_or_else(|| panic!("{a}"));
        assert!(a[at..].contains(&format!(r#"-9.6v-{thick}" fill="url(#v-backend-{})" class="v-edge s-backend"/>"#, node.width)), "{a}");
        assert!(a.find("node-shadow").unwrap() < a.find("data-trunk-of").unwrap() && a.find("data-trunk-of").unwrap() < at && at < a.rfind(r#"class="c-mask"/>"#).unwrap(), "{a}");
        // The tiles of one type and width share one gradient: the rim at the left edge, the bottom between the
        // corners, the right side at the right edge.
        assert_eq!(volume.matches("<linearGradient id=\"v-backend-").count(), 1, "{volume}");
        assert!(volume.contains(r#"<stop style="stop-color:var(--backend-rim)"/><stop offset="#) && volume.contains(r#"<stop offset="1" style="stop-color:var(--backend-right)"/></linearGradient>"#));
        assert!(group("b").contains(&format!("v{thin}c0 7.68")), "{}", group("b"));
        // A stack: the far card, then the near one, each moved down and right by the step.
        let c = group("c");
        let stack = &geometry.nodes[2];
        let card = |cards: f64| format!(r#"<path d="M{} {}h"#, stack.x + 9.6 + cards * step, stack.y + cards * step);
        assert!(c.find(&card(2.0)).unwrap() < c.find(&card(1.0)).unwrap(), "{c}");
        assert!(c.contains(r#"class="v-card vf-database s-database"/>"#) && c.contains(r#"class="v-card vn-database s-database"/>"#), "{c}");
        // The shadow covers the whole volume: a taller box under a tile, the three boxes of a stack.
        assert!(a.contains(&format!(r#"height="{}" rx="6" class="node-shadow""#, node.height + thick)), "{a}");
        let shadow = &c[c.find(r#"<g class="node-shadow">"#).unwrap()..];
        assert_eq!(shadow[..shadow.find("</g>").unwrap()].matches("<rect ").count(), 3, "{c}");
        // The trunk starts under the volume: under the tile, under the far card.
        for (id, reach) in [("a", thick), ("b", thin), ("c", 2.0 * step)] {
            let trunk = geometry.trunks.iter().find(|trunk| trunk.node == id).unwrap();
            let line = format!(r#"d="M {} {} L"#, trunk.from[0], trunk.from[1] + reach);
            assert!(group(id).contains(&line), "{line} in {}", group(id));
        }
        // Tones for the tiles of backend and the cards of database only, in each theme.
        assert_eq!(volume.matches("--backend-rim:").count(), 3, "{volume}");
        assert_eq!(volume.matches("--database-near:").count(), 3);
        assert!(!volume.contains("--database-rim") && !volume.contains("--backend-near"));
    }

    #[test]
    fn the_signals_of_a_sequence_run_one_after_another_in_one_round() {
        let geometry = drawn(
            r#"{"kind":"sequence","style":{"animation":"on"},"nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}],
            "relations":[{"from":"a","to":"b","label":"asks","reply":"ok"},{"from":"b","to":"b"},{"from":"b","to":"c","signal":["one","two"]},{"from":"e","to":"a","label":"far back"}]}"#,
        );
        // The interval 0: a new dot leaves the first step when the last step is over.
        let mut settings = Settings::for_tests();
        settings.sequence.signal_interval_seconds = 0.0;
        let model = settings.sequence.clone();
        let (turns, period) = crate::drawing::lines::signal_round(&geometry.edges, &model);
        // Every dot leaves when the dot before arrives; a reply takes the turn after its step. A short step takes
        // the slot of the model, a long one longer: its dot rides no faster than the model lets it.
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(turns[0][0], 0.0) && near(turns[1][0], 2.0 * turns[0][1]) && near(turns[2][0], turns[1][0] + turns[1][1]));
        assert!(near(turns[3][0], turns[2][0] + turns[2][1]) && near(period, turns[3][0] + turns[3][1] + model.signal_round_pause_seconds));
        assert!(near(turns[0][1], model.signal_slot_seconds) && near(turns[1][1], model.signal_slot_seconds));
        let far = geometry.edges[3].points[0][0] - geometry.edges[3].points[1][0];
        assert!(turns[3][1] > model.signal_slot_seconds && (turns[3][1] - far / model.signal_fastest_pixels_per_second).abs() <= 0.005);
        // The picture: a group for each dot and one more for its word — a dot and a dot with a word for the step
        // with a reply, two dots with words for the list of two words —
        // all on the clock of the round: the period, or two periods for the two words that take the rounds in turn.
        let svg = |settings: &Settings| crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let round = svg(&settings);
        let durations: Vec<&str> = round.split("<animateMotion dur=\"").skip(1).map(|rest| &rest[..rest.find('"').unwrap()]).collect();
        let (one, two) = (format!("{period}s"), format!("{}s", 2.0 * period));
        assert_eq!(durations.iter().filter(|duration| **duration == one).count(), 1 + 2 + 1 + 1);
        assert_eq!(durations.iter().filter(|duration| **duration == two).count(), 2 * 2);
        assert_eq!(durations.len(), 9);
        let begin = |start: f64| format!(r#"<animateMotion dur="{one}" begin="-{}s""#, ((period - start) * 100.0).round() / 100.0);
        assert!(round.contains(&begin(0.0)) && round.contains(&begin(turns[0][1])) && round.contains(&begin(turns[1][0])) && round.contains(&begin(turns[3][0])), "{round}");
        assert!(!round.contains("style=\"--signal-period"));
        // The speed of the model: a dot takes 2.7 seconds for a step between neighbours and rides no faster than
        // 107 pixels a second. The round of this picture: four turns of the slot — the reply has its own —, the long step, the pause.
        assert_eq!((model.signal_slot_seconds, model.signal_fastest_pixels_per_second, model.signal_round_pause_seconds), (2.7, 107.0, 0.9));
        assert!(near(period, 4.0 * 2.7 + (far / 107.0 * 100.0).round() / 100.0 + 0.9), "{period}");
        // One dot is on its way at any moment: the turns follow one another without a gap and without a meeting.
        let ends: Vec<f64> = turns.iter().zip(&geometry.edges).map(|(turn, edge)| turn[0] + turn[1] * if edge.reply.is_some() { 2.0 } else { 1.0 }).collect();
        assert!(turns.windows(2).zip(&ends).all(|(pair, end)| near(pair[1][0], *end)));
    }

    #[test]
    fn a_new_signal_leaves_the_first_step_every_interval() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"},{"id":"f","name":"F"},{"id":"g","name":"G"},{"id":"h","name":"H"}]"#;
        let picture = |relations: &str| drawn(&format!(r#"{{"kind":"sequence","style":{{"animation":"on"}},{nodes},"relations":[{relations}]}}"#));
        let settings = Settings::for_tests();
        let model = &settings.sequence;
        let (slot, interval) = (model.signal_slot_seconds, model.signal_interval_seconds);
        assert_eq!((slot, interval), (2.7, 8.1));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        // The stay of the dots of a step on its arrow: the ride, and the ride back of a reply.
        let stays = |geometry: &GeometryFile, turns: &[[f64; 2]]| -> Vec<f64> {
            turns.iter().zip(&geometry.edges).map(|(turn, edge)| turn[1] * if edge.reply.is_some() { 2.0 } else { 1.0 }).collect()
        };
        // Six steps between neighbours, one with a reply and one with two words: the chain takes seven slots,
        // and the dots of a step leave an interval apart, the first when the first dot of the picture reaches it.
        let geometry = picture(
            r#"{"from":"a","to":"b"},{"from":"b","to":"c","reply":"ok"},{"from":"c","to":"d","signal":["one","two"]},{"from":"d","to":"c"},{"from":"c","to":"b"},{"from":"b","to":"a"}"#,
        );
        let (turns, period) = crate::drawing::lines::signal_round(&geometry.edges, model);
        assert!(near(period, interval));
        let starts: Vec<f64> = turns.iter().map(|turn| turn[0]).collect();
        assert!(starts.iter().zip([0.0, 2.7, 8.1, 10.8, 13.5, 16.2]).all(|(start, expected)| near(*start, expected)), "{starts:?}");
        // The dot of the wave `wave` is on the step `step` from `at` on, for the stay of the step: no two waves
        // meet on an arrow, and at a moment late enough three dots ride, each on a step of its own.
        let at = |step: usize, wave: usize| starts[step] + wave as f64 * period;
        let stay = stays(&geometry, &turns);
        assert!((0..turns.len()).all(|step| at(step, 0) + stay[step] <= at(step, 1) + 1e-6));
        let riding = |moment: f64| (0..turns.len()).filter(|&step| (0..9).any(|wave| at(step, wave) <= moment && moment < at(step, wave) + stay[step])).count();
        assert_eq!([riding(1.0), riding(9.0), riding(17.0), riding(41.0)], [1, 2, 3, 3]);
        // The picture: every group runs on the period and starts at the start of its step, not before; the two
        // words of a list take the waves in turn, on two periods.
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let timings: Vec<&str> = svg.split("<animateMotion ").skip(1).map(|rest| &rest[..rest.find(" repeatCount").unwrap()]).collect();
        let timing = |period: f64, begin: &str| format!(r#"dur="{period}s" begin="{begin}s""#);
        let count = |wanted: String| timings.iter().filter(|timing| **timing == wanted).count();
        assert_eq!(timings.len(), 1 + 3 + 2 * 2 + 3);
        assert_eq!([count(timing(8.1, "-0")), count(timing(8.1, "2.7")), count(timing(8.1, "5.4")), count(timing(8.1, "16.2"))], [1, 1, 2, 1]);
        assert_eq!([count(timing(16.2, "8.1")), count(timing(16.2, "16.2"))], [2, 2]);
        // A long arrow: its dot would still ride when the next one leaves. The interval of the picture is the
        // next multiple of the slot above the ride; with a reply on that arrow, above the ride there and back.
        let long = picture(r#"{"from":"a","to":"b"},{"from":"a","to":"h"},{"from":"h","to":"g"},{"from":"g","to":"f"},{"from":"f","to":"e"}"#);
        let (turns, period) = crate::drawing::lines::signal_round(&long.edges, model);
        let ride = turns[1][1];
        assert!(ride > interval && near(period, ((ride / slot).floor() + 1.0) * slot) && period > ride && period - ride <= slot, "{ride} {period}");
        let replied = picture(r#"{"from":"a","to":"b"},{"from":"a","to":"h","reply":"ok"},{"from":"h","to":"g"},{"from":"g","to":"f"},{"from":"f","to":"e"},{"from":"e","to":"d"},{"from":"d","to":"c"},{"from":"c","to":"b"}"#);
        let (turns, period) = crate::drawing::lines::signal_round(&replied.edges, model);
        assert!(near(period, ((2.0 * turns[1][1] / slot).floor() + 1.0) * slot));
        assert!(stays(&replied, &turns).iter().all(|stay| *stay < period));
        // A short picture: the chain is over before an interval has passed, and starts anew after the pause.
        let short = picture(r#"{"from":"a","to":"b"},{"from":"b","to":"a"}"#);
        let (_, period) = crate::drawing::lines::signal_round(&short.edges, model);
        assert!(near(period, 2.0 * slot + model.signal_round_pause_seconds) && period < interval);
    }

    /// A sequence of `count` steps made up by the seed: every label of a few short words.
    /// A made-up sequence; `containers` — its blocks, over the steps `s0`, `s1` and so on.
    fn made_up_with(seed: u32, nodes: usize, count: usize, containers: &str, settings: &Settings) -> GeometryFile {
        let mut random = crate::random::Random::new(seed);
        let words = ["asks", "the", "dock", "for", "a", "pad", "and", "crew", "window", "of", "launch", "booking", "refused", "freighter"];
        let names: Vec<String> = (0..nodes).map(|node| format!(r#"{{"id":"n{node}","name":"N{node}"}}"#)).collect();
        let relations: Vec<String> = (0..count)
            .enumerate()
            .map(|(step, _)| {
                let (from, to) = (random.below(nodes), random.below(nodes));
                let label: Vec<&str> = (0..1 + random.below(24)).map(|_| *random.pick(&words)).collect();
                let technology = if random.chance(0.3) { r#","technology":"gRPC""# } else { "" };
                format!(r#"{{"id":"s{step}","from":"n{from}","to":"n{to}","label":"{}"{technology}}}"#, label.join(" "))
            })
            .collect();
        let spec = spec_from_json(&format!(
            r#"{{"kind":"sequence","nodes":[{}],"containers":[{containers}],"relations":[{}]}}"#,
            names.join(","),
            relations.join(",")
        ));
        build_sequence(&spec, "hash", &sequence_sizes(&spec, settings), settings).unwrap()
    }

    #[test]
    fn a_label_lies_within_its_arrow_clear_of_the_head() {
        let model = Settings::for_tests().sequence;
        let inset = model.label_inset_pixels;
        // The head grows with the line, and the label keeps clear of it at every width.
        let mut heads = Vec::new();
        for width in [1.5, 2.0, 3.0] {
            let mut settings = Settings::for_tests();
            settings.sequence.step_width_pixels = width;
            let model = &settings.sequence;
            let head = arrow_head(model)[0];
            heads.push(head);
            for seed in 1..=12 {
                let geometry = made_up_with(seed, 2 + seed as usize % 5, 30, "", &settings);
                assert!(label_warnings(&geometry, model).is_empty());
                for edge in &geometry.edges {
                    let [left, _, right, _] = edge.label.as_ref().unwrap().text_box.area();
                    let xs = || edge.points.iter().map(|point| point[0]);
                    let (first, last) = (xs().fold(f64::INFINITY, f64::min), xs().fold(0.0, f64::max));
                    if edge.from != edge.to {
                        // From one end of the arrow to the other: the inset from the end the arrow leaves,
                        // clear of the trunk and of the bar there, and the head with its gap from the end it
                        // points at.
                        let (tail, tip) = (edge.points[0][0], edge.points[1][0]);
                        let room = if tail < tip { [tail + inset, tip - head - HEAD_GAP] } else { [tip + head + HEAD_GAP, tail - inset] };
                        assert!(room[0] <= left + 0.01 && right <= room[1] + 0.01, "width {width} seed {seed} {}: {left}..{right} in {room:?}", edge.id);
                    } else if let Some(next) = geometry.trunks.iter().map(|trunk| trunk.from[0]).find(|x| *x > first) {
                        // Beside a hook: right of it, clear of the next trunk and of the bars on it.
                        assert!(last < left && right <= next - inset + 0.01, "seed {seed} {}", edge.id);
                        let bars = geometry.activations.iter().filter(|bar| bar.x < right && left < bar.x + bar.width);
                        let label = &edge.label.as_ref().unwrap().text_box;
                        assert!(bars.into_iter().all(|bar| bar.y + bar.height <= label.y || label.y + label.height <= bar.y), "seed {seed} {}", edge.id);
                    }
                }
            }
        }
        assert_eq!(heads, [8.0, 9.0, 11.0]);
        // A label as long as its arrow ends before the head, whichever way the arrow points, and a reply too;
        // a short one stays on the middle of its arrow.
        let geometry = sequence(
            r#"{"from":"a","to":"b","label":"asks for a pad and a loading crew"},{"from":"b","to":"a","label":"the pad and the launch window","line":"dashed"},{"from":"b","to":"c","label":"short"}"#,
        );
        let head = arrow_head(&model)[0] + HEAD_GAP;
        let label = |index: usize| geometry.edges[index].label.as_ref().unwrap().text_box.area();
        let tip = |index: usize| geometry.edges[index].points[1][0];
        assert!(label(0)[2] <= tip(0) - head && label(0)[2] > tip(0) - head - 30.0 && tip(1) + head <= label(1)[0]);
        assert_eq!((label(2)[0] + label(2)[2]) / 2.0, (geometry.edges[2].points[0][0] + tip(2)) / 2.0);
        // A label takes as many lines as its arrow asks for, more than three; one word wider than the arrow is
        // not cut: it stays whole, centred on the arrow, and the author is told.
        let long = "asks the bridge to start the engines of the ship and to report every single stage of the start back to the pilot who waits at the dock";
        let geometry = sequence(&format!(r#"{{"from":"a","to":"b","label":"{long}"}},{{"from":"b","to":"c","label":"Rindfleischetikettierungsueberwachungsaufgabenuebertragungsgesetz"}}"#));
        let label = |index: usize| geometry.edges[index].label.as_ref().unwrap();
        assert!(label(0).text.lines().count() > 3 && label(0).text.split_whitespace().collect::<Vec<_>>().join(" ") == long);
        assert_eq!(label(1).text.lines().count(), 1);
        let (ends, word) = (&geometry.edges[1].points, &label(1).text_box);
        assert!(word.x < ends[0][0] && (word.x + word.width / 2.0 - (ends[0][0] + ends[1][0]) / 2.0).abs() < 0.01);
        let warnings = label_warnings(&geometry, &model);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("relation r1: the label is ") && warnings[0].ends_with("a word is not cut — shorten the longest word"), "{warnings:?}");
    }

    #[test]
    fn a_label_over_several_trunks_stands_between_two_of_them_when_it_fits() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}]"#;
        let long = "a long answer that has to cross all the trunks because no gap between two of them holds it without many more lines";
        let geometry = drawn(&format!(
            r#"{{"kind":"sequence",{nodes},"containers":[{{"id":"out","label":"alt","type":"backend","contains":["in","far"]}},{{"id":"in","label":"loop","contains":["wide","back"]}}],
            "relations":[{{"from":"a","to":"e","label":"short"}},{{"from":"e","to":"a","label":"back"}},{{"from":"a","to":"d","label":"asks for a pad and a loading crew"}},
            {{"id":"far","from":"b","to":"e","label":"between"}},{{"id":"wide","from":"a","to":"e","label":"{long}"}},{{"id":"back","from":"e","to":"b","label":"{long}"}}]}}"#
        ));
        let trunk = |node: usize| geometry.trunks[node].from[0];
        let label = |index: usize| &geometry.edges[index].label.as_ref().unwrap().text_box;
        let crossed = |index: usize| (0..5).filter(|&node| label(index).x < trunk(node) && trunk(node) < label(index).x + label(index).width).count();
        // A short label over five trunks: in a gap, the nearest to the middle of the arrow and, of two as near,
        // the one on the side of the source; it crosses no trunk and no bar.
        assert!(trunk(1) < label(0).x && label(0).x + label(0).width < trunk(2));
        assert!(trunk(2) < label(1).x && label(1).x + label(1).width < trunk(3));
        assert_eq!([crossed(0), crossed(1), crossed(2), crossed(3)], [0, 0, 0, 0]);
        // A label that fits the arrow on one line and a gap on two takes the gap: one line more is its price.
        assert_eq!(geometry.edges[2].label.as_ref().unwrap().text.lines().count(), 2);
        // A long label would take many more lines in a gap: it is centred on its arrow, over the trunks between
        // the two ends and clear of the trunks of its ends.
        for index in [4, 5] {
            let (edge, text_box) = (&geometry.edges[index], label(index));
            assert!(crossed(index) >= 2 && edge.label.as_ref().unwrap().text.lines().count() <= 2);
            assert!((text_box.x + text_box.width / 2.0 - (edge.points[0][0] + edge.points[1][0]) / 2.0).abs() < 0.01);
        }
        // Only such a label gets a plate. The plate has the colour of the page and, over it, the fill of every
        // block around it, the outer one first, as the frames themselves are drawn: the typed one at the share
        // of opacity of a typed frame. Each layer names its frame: it dims and lights with it.
        let settings = Settings::for_tests();
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let group = |id: &str| {
            let start = svg.find(&format!(r#"<g data-edge-from="a" data-edge-to="e" data-edge-id="{id}""#)).or(svg.find(&format!(r#"data-edge-id="{id}" data-edge-label"#))).unwrap();
            &svg[start..start + svg[start..].find("</g>").unwrap()]
        };
        let plate = group("wide");
        let shape = format!(r#"x="{}" y="{}" width="{}" height="{}" rx="3""#, label(4).x, label(4).y, label(4).width, label(4).height);
        let layers = format!(
            r#"<rect {shape} class="c-canvas"/><rect data-frame-id="out" {shape} class="c-backend" fill-opacity="0.3" stroke-width="0"/><rect data-frame-id="in" {shape} class="c-region" stroke-width="0"/><text"#
        );
        assert!(plate.contains(&layers), "{plate}");
        let frames: Vec<&str> = geometry.frames.iter().filter(|frame| frame.steps.iter().any(|step| step == "wide")).map(|frame| frame.id.as_str()).collect();
        assert_eq!(frames, ["out", "in"]);
        assert!(svg.find(r#"<path data-frame-id="out""#) < svg.find(r#"<path data-frame-id="in""#));
        // A label in a gap and a label outside the blocks have none.
        assert_eq!(svg.matches(r#"class="c-canvas"/>"#).count(), 2);
        assert_eq!(svg.matches(r#"<rect data-frame-id="in""#).count(), 2);
        assert!(svg.contains("rect[data-frame-id]"));
    }

    #[test]
    fn the_hover_signals_of_a_sequence_run_as_a_chain() {
        let geometry = sequence(r#"{"from":"a","to":"b","label":"asks"},{"from":"b","to":"c"}"#);
        let mut settings = Settings::for_tests();
        let svg = |settings: &Settings| crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // The picture of a sequence carries the script of the chain with the slot and the speed of the model.
        let chained = svg(&settings);
        assert_eq!(chained.matches("<script>").count(), 2);
        assert!(chained.contains("var SLOT = 1.35;") && chained.contains("var FASTEST = 320;") && chained.contains("data-step-chain"));
        settings.sequence.hover_slot_seconds = 2.7;
        assert!(svg(&settings).contains("var SLOT = 2.7;"));
    }

    #[test]
    fn a_loop_is_a_hook_beside_its_trunk_with_the_label_to_the_right() {
        let geometry = sequence(
            r#"{"from":"a","to":"b","label":"in"},{"from":"b","to":"b","label":"checks the seals of every crate twice"},{"from":"c","to":"c","label":"1. log"},{"from":"b","to":"a"}"#,
        );
        let model = Settings::for_tests().sequence;
        let x = geometry.trunks[1].from[0];
        let hook = &geometry.edges[1].points;
        let (top, bottom) = (hook[0][1], hook[3][1]);
        // The hook leaves the right edge of the bar of its node and comes back to it; it reaches as far from
        // that edge as from a bare trunk.
        let x = x + model.activation_width_pixels / 2.0;
        assert_eq!(hook, &[[x, top], [x + model.loop_width_pixels, top], [x + model.loop_width_pixels, bottom], [x, bottom]]);
        assert_eq!(bottom - top, model.loop_height_pixels);
        assert!(top > geometry.edges[0].points[0][1]);
        let label = &geometry.edges[1].label.as_ref().unwrap().text_box;
        assert_eq!(label.x, x + model.loop_width_pixels + model.loop_label_gap_pixels);
        assert!(label.x + label.width <= geometry.trunks[2].from[0]);
        assert!((label.y + label.height / 2.0 - (top + bottom) / 2.0).abs() < 0.01);
        // The loop of the last node: its label is inside the picture; the next step starts below the hook.
        let last = geometry.edges[2].label.as_ref().unwrap();
        assert!(last.step_badge);
        assert!(last.text_box.x + last.text_box.width < geometry.view_box[0]);
        assert!(geometry.edges[2].points[0][1] > bottom);
        assert!(geometry.edges[3].points[0][1] > geometry.edges[2].points[3][1]);
    }
    /// The arrows of a line: `ab` — from the node `a` to the node `b`; then `+` — `activate: true`, `x` —
    /// `activate: false`, `-` — `deactivate: true`, `~` — `deactivate: false`.
    fn arrows(line: &str) -> Vec<Arrow> {
        let arrow = |word: &str| {
            let place = |at: usize| (word.as_bytes()[at] - b'a') as usize;
            let mark = |yes: char, no: char| if word.contains(yes) { Some(true) } else if word.contains(no) { Some(false) } else { None };
            Arrow { from: place(0), to: place(1), activate: mark('+', 'x'), deactivate: mark('-', '~') }
        };
        line.split_whitespace().map(arrow).collect()
    }

    /// The bars of a line of arrows, each as its node, its depth, its kind and its first and last arrow; then
    /// the arrows with a `deactivate` that closed nothing.
    fn bars(line: &str, mode: crate::spec::Activations) -> String {
        let found = activations(&arrows(line), mode);
        let kind = |kind: BarKind| match kind {
            BarKind::Initiator => 'i',
            BarKind::Call => 'c',
            BarKind::Stub => 's',
            BarKind::Loop => 'l',
        };
        let name = |bar: &Bar| format!("{}{}{}{}-{}", (b'a' + bar.node as u8) as char, bar.depth, kind(bar.kind), bar.first, bar.last);
        let mut words: Vec<String> = found.bars.iter().map(name).collect();
        words.extend(found.unclosed.iter().map(|at| format!("unclosed{at}")));
        words.join(" ")
    }

    #[test]
    fn the_activations_of_a_sequence_are_read_from_its_arrows() {
        use crate::spec::Activations as Mode;
        let cases = [
            // A request and its response; a chain of calls with the replies back in their order.
            ("ab ba", "a0i0-1 b0c0-1"),
            ("ab bc cd dc cb ba", "a0i0-5 b0c0-5 c0c1-4 d0c2-3"),
            // The initiator makes two calls, is quiet while others act, acts again: one bar. A callee that was
            // called again after its answer has two.
            ("ab ba ac ca dc cd ab ba", "a0i0-7 b0c0-1 c0c2-3 d0i4-5 c0c4-5 b0c6-7"),
            ("ab ba ab ba", "a0i0-3 b0c0-1 b0c2-3"),
            // A reply in each of two branches, an answer in parts, an acknowledgement with work before the
            // result: one bar through all of it.
            ("ab bc cb ba cb ba", "a0i0-5 b0c0-5 c0c1-4"),
            ("ab ba ba", "a0i0-2 b0c0-2"),
            ("ab ba bc cb ba", "a0i0-4 b0c0-4 c0c2-3"),
            // A call with no reply: a stub at both ends; with work after it on the callee: a bar to its end.
            ("ab", "a0s0-0 b0s0-0"),
            ("ab bc cb", "a0s0-0 b0c0-2 c0c1-2"),
            // A reply past the bar between: it answers the bar up the chain, and the bar it passed waits no
            // longer and ends at its last arrow. A second such reply prolongs the same bars.
            ("ab bc ca", "a0i0-2 b0c0-1 c0c1-2"),
            ("ab bc ca ca", "a0i0-3 b0c0-1 c0c1-3"),
            // An arrow up the chain is a call once that call was answered by another: the bar it meets waits
            // for nothing and is over, and the sender, which had replied, starts a bar of its own.
            ("ab bc cb ba ca", "a0i0-3 b0c0-3 c0c1-2 a0s4-4 c0s4-4"),
            // A bar that waits for nothing is not a parent: two messages with no reply are two stubs. A bar that
            // waits for a reply is one: the call that arrives is nested on it.
            ("ab ab", "a0i0-1 b0s0-0 b0s1-1"),
            ("ab bc ab", "a0i0-2 b0c0-1 c0s1-1 b1s2-2"),
            // A bar ends at its last reply: what its node sends later, with the reply it gets, is a new bar.
            ("ab ba bc cb", "a0i0-1 b0c0-1 c0c2-3 b0i2-3"),
            // A call back to the caller reads as a reply, and the next arrow as a new call; marked, it is a bar
            // nested on the bar of the caller.
            ("ab ba ab ba", "a0i0-3 b0c0-1 b0c2-3"),
            ("ab ba+ ab ba", "a0i0-3 b0c0-3 a1c1-2"),
            // A loop is an event of the bar of its node and opens nothing, alone on a trunk too; marked, it is a
            // bar over the hook, one deeper.
            ("ab bb ba cc", "a0i0-2 b0c0-2"),
            ("ab bb+ ba cc+", "a0i0-2 b0c0-2 b1l1-1 c0l3-3"),
            // A bar closed by a mark is closed for good: what its node sends next starts a new one.
            ("ab ba- bc cb", "a0i0-1 b0c0-1 b0i2-3 c0c2-3"),
            // A notification opens nothing. An arrow to the caller that is told not to answer leaves the call
            // waiting: the answer comes after.
            ("ab bcx ba", "a0i0-2 b0c0-2"),
            ("ab ba~ ba", "a0i0-2 b0c0-2"),
            // Both marks on one arrow: the bar of the sender closes, the bar of the receiver opens.
            ("ab bc+- cb", "a0s0-0 b0c0-1 c0c1-2 b0s2-2"),
            // Three levels on one trunk: two calls back, each marked.
            ("ab bc cb+ bd db+ bd db bc cb ba", "a0i0-9 b0c0-9 c0c1-8 b1c2-7 d0c3-6 b2c4-5"),
            // A `deactivate` with no bar to close is named.
            ("ab- ba", "a0i0-1 b0c0-1 unclosed0"),
            ("aa-", "unclosed0"),
        ];
        for (line, expected) in cases {
            assert_eq!(bars(line, Mode::Auto), expected, "{line}");
        }
        // The marks alone: no bar of an initiator, no bar for an arrow without a mark. A bar that nothing closes
        // lasts to the last arrow of its node; nested bars; a loop.
        let marked = [
            ("ab ba", ""),
            ("ab+ bc cb ba-", "b0c0-3"),
            ("ab+ ba ac+ ab cb", "b0c0-4 c0c2-4"),
            ("ab+ cb+ bc- ba-", "b0c0-3 b1c1-2"),
            ("ab+", "b0s0-0"),
            ("ab+ bb+ ba-", "b0c0-2 b1l1-1"),
            ("ab ba-", "unclosed1"),
        ];
        for (line, expected) in marked {
            assert_eq!(bars(line, Mode::Marked), expected, "{line}");
        }
        // Off: nothing, and no arrow attaches to anything.
        let off = activations(&arrows("ab+ ba-"), Mode::Off);
        assert_eq!(off, Activations { bars: Vec::new(), ends: vec![[None, None]; 2], unclosed: Vec::new() });
        // An end attaches to the deepest bar drawn there: the arrow that opens a bar ends at the new one, a
        // reply leaves the bar it answers, a loop keeps to the bar of its node, an arrow that opens nothing ends
        // on the bare trunk.
        let found = activations(&arrows("ab ba+ ab bb bcx ba"), Mode::Auto);
        assert_eq!(bars("ab ba+ ab bb bcx ba", Mode::Auto), "a0i0-5 b0c0-5 a1c1-2");
        assert_eq!(found.ends, [[Some(0), Some(1)], [Some(1), Some(2)], [Some(2), Some(1)], [Some(1), Some(1)], [Some(1), None], [Some(1), Some(0)]]);
    }

    #[test]
    fn a_bar_lies_on_its_trunk_and_the_arrows_end_at_its_edges() {
        let relations = r#"{"from":"a","to":"b","label":"asks"},{"from":"b","to":"b","label":"thinks"},{"from":"b","to":"a","label":"calls back","activate":true},{"from":"a","to":"b"},{"from":"b","to":"a"},{"from":"c","to":"b","label":"tells"}"#;
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B","type":"database"},{"id":"c","name":"C"}]"#;
        let with = |style: &str| drawn(&format!(r#"{{"kind":"sequence","style":{{{style}}},{nodes},"relations":[{relations}]}}"#));
        let (geometry, off) = (with(""), with(r#""activations":"off""#));
        let model = Settings::for_tests().sequence;
        let (width, margin) = (model.activation_width_pixels, model.activation_margin_pixels);
        let [a, b, c] = [0, 1, 2].map(|place| geometry.trunks[place].from[0]);
        let y = |index: usize| geometry.edges[index].points[0][1];
        // The initiator, the callee, the bar nested on the initiator, the stubs of the last arrow.
        let bars: Vec<(&str, usize, [f64; 4])> = geometry.activations.iter().map(|bar| (bar.node.as_str(), bar.depth, [bar.x, bar.y, bar.width, bar.height])).collect();
        assert_eq!(bars[0], ("a", 0, [a - width / 2.0, y(0) - margin, width, y(4) - y(0) + 2.0 * margin]));
        assert_eq!(bars[1], ("b", 0, [b - width / 2.0, y(0) - margin, width, y(4) - y(0) + 2.0 * margin]));
        assert_eq!(bars[2], ("a", 1, [a, y(2) - margin, width, y(3) - y(2) + 2.0 * margin]));
        assert_eq!(bars[3], ("c", 0, [c - width / 2.0, y(5) - margin, width, margin + model.activation_stub_pixels]));
        assert_eq!(bars[4], ("b", 0, [b - width / 2.0, y(5) - margin, width, margin + model.activation_stub_pixels]));
        assert!(model.activation_stub_pixels < notch(&model));
        // An arrow runs from the edge of a bar to the edge of a bar, on the sides the two face each other; into
        // a nested bar, to its own edge; the hook leaves the right edge of the bar and comes back to it.
        let xs = |index: usize| -> Vec<f64> { geometry.edges[index].points.iter().map(|point| point[0]).collect() };
        assert_eq!(xs(0), [a + width / 2.0, b - width / 2.0]);
        assert_eq!(xs(1), [b + width / 2.0, b + width / 2.0 + model.loop_width_pixels, b + width / 2.0 + model.loop_width_pixels, b + width / 2.0]);
        assert_eq!(xs(2), [b - width / 2.0, a + width]);
        assert_eq!(xs(3), [a + width, b - width / 2.0]);
        assert_eq!(xs(5), [c - width / 2.0, b + width / 2.0]);
        // Switched off: no bar, and every arrow from axis to axis. Nothing else moves but a hook with its label,
        // by the edge of its bar, and a label with the middle of its arrow: the heights of the steps and the
        // picture are those of the bars on.
        assert!(off.activations.is_empty());
        assert_eq!(off.edges[0].points, [[a, y(0)], [b, y(0)]]);
        assert_eq!(off.edges[1].points[0], [b, y(1)]);
        for (with, without) in geometry.edges.iter().zip(&off.edges) {
            let ys = |edge: &EdgeGeometry| -> Vec<f64> { edge.points.iter().map(|point| point[1]).collect() };
            assert_eq!(ys(with), ys(without));
            let middle = |edge: &EdgeGeometry| (edge.points[0][0] + edge.points[edge.points.len() - 1][0]) / 2.0;
            let aside = if with.from == with.to { width / 2.0 } else { middle(with) - middle(without) };
            let label = |edge: &EdgeGeometry, aside: f64| edge.label.as_ref().map(|label| label.text_box.area()).map(|[left, top, right, bottom]| [left + aside, top, right + aside, bottom]);
            assert_eq!(label(with, 0.0), label(without, aside));
        }
        assert_eq!((geometry.view_box, geometry.trunks[0].to), (off.view_box, off.trunks[0].to));
        // The picture: a bar is a plate and a rectangle in the colours of its node, in the group of the node
        // after its trunk and before its box, and catches the pointer for its node. With the bars off the picture has
        // none, and the layout of the geometry does not name them.
        let settings = Settings::for_tests();
        let svg = |geometry: &GeometryFile| crate::drawing::svg::render_svg(geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let (on, none) = (svg(&geometry), svg(&off));
        assert_eq!((on.matches("<rect data-bar-of=").count(), none.matches("data-bar-of").count()), (5, 0));
        let group = on.find(r#"<g id="node-b""#).unwrap();
        let bar = on.find(r#"<rect data-bar-of="b""#).unwrap();
        assert!(group < on.find(r#"<path data-trunk-of="b""#).unwrap() && on.find(r#"<path data-trunk-of="b""#).unwrap() < bar);
        assert!(bar < group + on[group..].find("</g>").unwrap() && bar < group + on[group..].find(r#"<path d="M" class="c-mask"/>"#).or(on[group..].find(r#"class="c-mask"/>"#)).unwrap());
        let shape = format!(r#"x="{}" y="{}" width="{width}" height="{}" rx="1.5""#, b - width / 2.0, y(0) - margin, y(4) - y(0) + 2.0 * margin);
        assert!(on.contains(&format!(r#"<rect {shape} class="c-mask" pointer-events="none"/><rect data-bar-of="b" {shape} class="c-database" stroke-width="1"/>"#)), "{on}");
        assert!(!serde_json::to_string(&off).unwrap().contains(r#""activations":["#) && serde_json::to_string(&geometry).unwrap().contains(r#""activations":[{"node":"a","depth":0"#));
        // A `deactivate` that closes nothing is told to the author, by the id of the relation.
        let spec = spec_from_json(&format!(r#"{{"kind":"sequence",{nodes},"relations":[{{"id":"late","from":"c","to":"a","deactivate":true}}]}}"#));
        assert_eq!(activation_warnings(&spec), ["relation late: deactivate — c has no activation to close at this arrow"]);
    }

    fn drawn(spec: &str) -> GeometryFile {
        let settings = Settings::for_tests();
        let spec = spec_from_json(spec);
        build_sequence(&spec, "hash", &sequence_sizes(&spec, &settings), &settings).unwrap()
    }

    #[test]
    fn frames_go_around_their_nodes_in_the_row_and_nest() {
        let geometry = drawn(
            r#"{"kind":"sequence","nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C","table":[["id","uuid"],["name","text"],["at","timestamp"]]},{"id":"d","name":"D"}],
            "containers":[{"id":"inner","label":"Inner","contains":["c"],"type":"database","href":"docs/inner.html","line":"dotted"},{"id":"outer","contains":["b","inner"]}],
            "relations":[{"from":"a","to":"d","label":"over"}]}"#,
        );
        // The outer frame first, as the renderer draws them; a frame without a label is titled by its id.
        let (outer, inner) = (&geometry.frames[0], &geometry.frames[1]);
        assert_eq!((outer.id.as_str(), outer.label.as_str(), outer.depth), ("outer", "outer", 2));
        assert_eq!((inner.label.as_str(), inner.depth, inner.frame_type.as_deref()), ("Inner", 1, Some("database")));
        // A frame takes the line of its container, else that of the frames of the model.
        let model = Settings::for_tests().sequence;
        assert_eq!((inner.href.as_deref(), inner.line, outer.line), (Some("docs/inner.html"), LineStyle::Dotted, model.frame_line));
        let right = |frame: &FrameGeometry| frame.x + frame.width;
        let bottom = |frame: &FrameGeometry| frame.y + frame.height;
        let [a, b, c, d] = &geometry.nodes[..] else { panic!() };
        // The inner frame holds its node, the outer one holds the inner frame and its own node; the titles
        // stand in the top-left corners, one under the other, above the nodes.
        assert!(inner.x < c.x && right(inner) > c.x + c.width && inner.y < c.y && bottom(inner) > c.y + c.height);
        assert!(outer.x < b.x && outer.x < inner.x && right(outer) > right(inner) && outer.y < inner.y && bottom(outer) > bottom(inner));
        assert!(outer.title.y + outer.title.height <= inner.y && inner.title.y + inner.title.height <= c.y);
        assert!(outer.y >= Settings::for_tests().render.canvas_margin_pixels);
        // No border touches a foreign node or another border; the row keeps its line and its plain gap elsewhere.
        assert!(a.x + a.width < outer.x && right(outer) < d.x && b.x + b.width < inner.x);
        assert_eq!((a.y, b.y, c.y), (d.y, d.y, d.y));
        // The first step starts under the lowest frame; the trunks start at their nodes and cross the borders.
        assert!(geometry.edges[0].label.as_ref().unwrap().text_box.y > bottom(outer));
        assert_eq!(geometry.trunks[2].from[1], c.y + c.height);
        // Without containers the gap is the plain one.
        let plain = sequence(r#"{"from":"a","to":"b"}"#);
        assert!(plain.frames.is_empty());
        assert!(b.x - a.x > plain.nodes[1].x - plain.nodes[0].x);
    }

    #[test]
    fn a_block_is_a_frame_around_its_steps_and_a_nested_one_lies_inside() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}]"#;
        let relations = r#"{"from":"a","to":"b","label":"before"},{"id":"one","from":"b","to":"c","label":"first"},{"id":"two","from":"c","to":"b","label":"second","hint":"A hint."},{"id":"hook","from":"c","to":"c","label":"a loop of the last node with a label of two lines"},{"id":"four","from":"b","to":"c"},{"from":"c","to":"a","label":"after"}"#;
        let containers = r#"{"id":"out","label":"alt: outer","contains":["one","in","four"],"type":"database","href":"docs/alt.html"},{"id":"in","contains":["two","hook"],"line":"dotted"}"#;
        let with = |containers: &str| drawn(&format!(r#"{{"kind":"sequence",{nodes},"containers":[{containers}],"relations":[{relations}]}}"#));
        let (geometry, plain) = (with(containers), with(""));
        let model = Settings::for_tests().sequence;
        // The outer frame first; a block carries the ids of its steps, those of the block inside counted.
        let (outer, inner) = (&geometry.frames[0], &geometry.frames[1]);
        assert_eq!((outer.id.as_str(), outer.label.as_str(), outer.depth, outer.frame_type.as_deref()), ("out", "alt: outer", 2, Some("database")));
        assert_eq!((inner.label.as_str(), inner.depth, inner.line, outer.line), ("in", 1, LineStyle::Dotted, model.frame_line));
        assert_eq!((outer.steps.join(" "), inner.steps.join(" ")), ("one two hook four".to_string(), "two hook".to_string()));
        assert_eq!(outer.href.as_deref(), Some("docs/alt.html"));
        let right = |frame: &FrameGeometry| frame.x + frame.width;
        let bottom = |frame: &FrameGeometry| frame.y + frame.height;
        // A frame holds the arrows and the labels of its steps, with the padding at its sides.
        for frame in [outer, inner] {
            for edge in geometry.edges.iter().filter(|edge| frame.steps.contains(&edge.id)) {
                let label = edge.label.iter().map(|label| label.text_box.area());
                for [left, top, far, low] in label.chain(edge.points.windows(2).map(|pair| [pair[0][0].min(pair[1][0]), pair[0][1], pair[0][0].max(pair[1][0]), pair[1][1]])) {
                    assert!(frame.x + model.block_side_pixels <= left && far + model.block_side_pixels <= right(frame), "{} {}", frame.id, edge.id);
                    assert!(frame.y + model.step_top_pixels <= top && low + model.block_bottom_pixels <= bottom(frame), "{} {}", frame.id, edge.id);
                    assert!(!meets(&[left, top, far, low + 0.01], &frame.title.area(), 0.0), "{} {}", frame.id, edge.id);
                }
            }
        }
        // The inner frame starts at the trunk of `b` and ends past the label of the loop; the outer one touches
        // the same trunks and is wider by the inset on both sides; the inner one lies under the title of the outer.
        assert_eq!(inner.x, geometry.trunks[1].from[0] - model.block_side_pixels);
        let hook = &geometry.edges[3].label.as_ref().unwrap().text_box;
        assert_eq!(right(inner), hook.x + hook.width + model.block_side_pixels);
        assert_eq!((outer.x, right(outer)), (inner.x - model.block_inset_pixels, right(inner) + model.block_inset_pixels));
        assert!(outer.title.y + outer.title.height <= inner.y && bottom(inner) + model.block_bottom_pixels <= bottom(outer));
        // The titles start just right of the leftmost trunk of their blocks and of the bar on it, one under the other.
        let trunk = geometry.trunks[1].from[0];
        let bars = geometry.activations.iter().filter(|bar| bar.node == "b" && bar.y <= outer.y && outer.y <= bar.y + bar.height);
        let edge = bars.map(|bar| bar.x + bar.width).fold(trunk, f64::max);
        assert!(edge > trunk);
        assert_eq!((outer.title.x, outer.title.y), (edge + text::FRAME_TITLE_INSET, outer.y + text::FRAME_TITLE_INSET));
        assert!(inner.title.x == outer.title.x && inner.y > outer.title.y + outer.title.height);
        // The steps before the block stay. The top border lies below the arrow before the block; the steps of
        // a block lie between its borders; the step after this block overlaps it from side to side with its
        // label too, so it lies wholly below the bottom border; the arrows keep their order across the borders.
        let y = |geometry: &GeometryFile, index: usize| geometry.edges[index].points[0][1];
        assert_eq!(y(&geometry, 0), y(&plain, 0));
        assert!(outer.y >= y(&geometry, 0) + model.block_top_pixels);
        assert!(bottom(inner) < y(&geometry, 4) - arrow_head(&model)[1] / 2.0 && y(&geometry, 4) < bottom(outer));
        let after = boxes(&geometry.edges[5], &model);
        assert!(after.iter().all(|rect| rect[1] >= bottom(outer) + model.step_top_pixels));
        assert!((1..6).all(|index| y(&geometry, index) >= y(&geometry, index - 1) + notch(&model)));
        // A frame narrower than its title grows to the right; two blocks one after another stand apart.
        let pair = with(r#"{"id":"x","label":"a title much longer than the arrow of its only step is","contains":["one"]},{"id":"y","contains":["two"]}"#);
        let (first, second) = (&pair.frames[0], &pair.frames[1]);
        assert!(first.width > second.width && first.x == second.x);
        assert_eq!(right(first), first.title.x + first.title.width + text::FRAME_TITLE_INSET);
        assert_eq!(second.y - bottom(first), model.block_top_pixels);
        // The steps of two blocks on the same trunks never mix: whatever the second one draws lies below the first.
        assert!(boxes(&pair.edges[2], &model).iter().all(|rect| rect[1] > bottom(first)));
        assert!(boxes(&pair.edges[1], &model).iter().all(|rect| rect[3] < bottom(first) && rect[1] > first.y));
        // The picture names its blocks to the hover script, and a picture without blocks has no second script.
        assert!(geometry.edges[2].hint.is_some());
        let settings = Settings::for_tests();
        let svg = |geometry: &GeometryFile| crate::drawing::svg::render_svg(geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let drawn = svg(&geometry);
        assert!(drawn.contains(r#"<path data-frame-id="in" data-frame-steps="[&quot;two&quot;,&quot;hook&quot;]" d="M"#), "{drawn}");
        // A block is drawn as a frame of nodes: the line, the colours of its type and the fill at the share of
        // the model, the outline of the frames of a sequence. The inner block lies inside the outer one, so its
        // fill adds to the fill around it.
        let outline = format!(r#"stroke-width="{}" stroke-opacity="{}""#, model.frame_width_pixels, model.frame_opacity);
        assert!(drawn.contains(&format!(r#"class="c-region line-dotted" {outline}/>"#)), "{drawn}");
        assert!(drawn.contains(&format!(r#"class="c-database{}" fill-opacity="{}" {outline}/>"#, model.frame_line.class(), settings.render.container_fill_opacity)));
        assert!(!drawn.contains("stroke-opacity=\"0.55\"") && drawn.find(r#"data-frame-id="out""#) < drawn.find(r#"data-frame-id="in""#));
        assert!(inner.x > outer.x && inner.y > outer.y && right(inner) < right(outer) && bottom(inner) < bottom(outer));
        // The scripts: the hover, the hints, the hover of the blocks, the chain of the hover signals.
        assert_eq!((drawn.matches("<script>").count(), svg(&plain).matches("<script>").count()), (4, 3));
        assert!(!svg(&plain).contains("data-frame-steps"));
    }

    #[test]
    fn a_hint_changes_nothing_of_the_steps() {
        let hint = r#""hint":"Two short paragraphs.\n\nThe <b>second</b> one.""#;
        let steps = |hint: &str| format!(r#"{{"from":"a","to":"c","label":"over the middle trunk"{hint}}},{{"from":"b","to":"b","label":"checks"{hint}}},{{"from":"c","to":"b","label":"back"}}"#);
        let (hinted, plain) = (sequence(&steps(&format!(",{hint}"))), sequence(&steps("")));
        // A loop with a hint is as wide as a plain one; every step keeps its line; the geometry keeps the text.
        assert!(hinted.edges.iter().zip(&plain.edges).all(|(one, other)| one.points == other.points));
        assert_eq!(hinted.view_box, plain.view_box);
        assert_eq!(hinted.edges[1].hint.as_deref(), Some("Two short paragraphs.\n\nThe <b>second</b> one."));
    }

    #[test]
    fn a_participant_shows_its_hint_over_its_head_and_a_block_over_its_border() {
        let geometry = drawn(
            r#"{"kind":"sequence","nodes":[{"id":"a","name":"A","hint":"Head."},{"id":"b","name":"B"}],"containers":[{"id":"block","label":"Block","contains":["one"],"hint":"Border."}],"relations":[{"id":"one","from":"a","to":"b"}]}"#,
        );
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &Settings::for_tests().render, &Settings::for_tests().sequence);
        // The group of the participant holds no hint: the trunk and the bars come before the group of its head.
        let group = svg.find(r#"data-node-id="a""#).unwrap();
        let tag = &svg[group..group + svg[group..].find('>').unwrap()];
        assert!(!tag.contains("data-hint"), "{tag}");
        let (trunk, head) = (svg.find(r#"data-trunk-of="a""#).unwrap(), svg.find(r#"<g data-hint="&lt;p&gt;Head.&lt;/p&gt;">"#).unwrap());
        assert!(group < trunk && trunk < head, "{svg}");
        // The face of the block holds no hint; a line along its border does.
        let face = svg.find(r#"data-frame-id="block""#).unwrap();
        assert!(!svg[face..face + svg[face..].find('>').unwrap()].contains("data-hint"));
        assert!(svg.contains(r#"<path data-frame-border="block" data-hint="&lt;p&gt;Border.&lt;/p&gt;" d="M"#), "{svg}");
    }

    #[test]
    fn a_step_after_a_block_clears_only_what_it_overlaps_from_side_to_side() {
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"},{"id":"d","name":"D"},{"id":"e","name":"E"}]"#;
        let picture = |containers: &str, relations: &str| drawn(&format!(r#"{{"kind":"sequence",{nodes},"containers":[{containers}],"relations":[{relations}]}}"#));
        let model = Settings::for_tests().sequence;
        let (room, half) = (model.step_top_pixels, arrow_head(&model)[1] / 2.0);
        let label = |geometry: &GeometryFile, index: usize| geometry.edges[index].label.as_ref().unwrap().text_box.area();
        let y = |geometry: &GeometryFile, index: usize| geometry.edges[index].points[0][1];
        // A block on the trunk of `d`, then a reply from `d` to `a`: its arrow ends inside the width of the block
        // and stays below the bottom border by the room of a step; its label stands in a gap far to the left,
        // 3 px above its arrow as ever, and so beside the block, above its bottom border.
        let relations = r#"{"from":"a","to":"d","label":"asks"},{"id":"in","from":"d","to":"d","label":"weighs the crate"},{"from":"d","to":"a","label":"pad and window","line":"dashed"},{"from":"a","to":"b"}"#;
        let geometry = picture(r#"{"id":"loop","label":"loop: every crate","contains":["in"]}"#, relations);
        let frame = geometry.frames[0].area();
        assert_eq!(y(&geometry, 2), frame[3] + room + half);
        assert_eq!(label(&geometry, 2)[3] + model.label_gap_pixels, y(&geometry, 2));
        assert!(label(&geometry, 2)[2] + room <= frame[0] && label(&geometry, 2)[1] < frame[3]);
        // The bare arrow after it is a notch below, as with no block at all.
        assert_eq!(y(&geometry, 3), y(&geometry, 2) + notch(&model));
        // A label that would stand closer to the frame than the room of a step goes below the border with its
        // arrow: a label over the trunks, and a label in a gap next to the block.
        let wide = picture(
            r#"{"id":"loop","contains":["in"]}"#,
            r#"{"id":"in","from":"c","to":"c","label":"weighs"},{"from":"e","to":"a","label":"a label long enough to lie over the trunks from the first one to the last one of the row of this sequence, for no gap holds it"}"#,
        );
        assert!(label(&wide, 1)[1] >= wide.frames[0].area()[3] + room);
        // A step before a block is not moved by it, and the arrows keep their order across its borders.
        let plain = picture("", relations);
        assert_eq!(y(&geometry, 0), y(&plain, 0));
        assert!(geometry.frames[0].y >= y(&geometry, 0) + model.block_top_pixels);
        // Two blocks one after another on different trunks stand side by side; the arrow of the second is
        // below the arrow of the first, and neither frame holds a step of the other.
        let pair = picture(
            r#"{"id":"x","contains":["one"]},{"id":"y","contains":["two"]}"#,
            r#"{"id":"one","from":"a","to":"b","label":"left"},{"id":"two","from":"d","to":"e","label":"right"},{"from":"e","to":"c"}"#,
        );
        let (first, second) = (pair.frames[0].area(), pair.frames[1].area());
        assert!(first[2] < second[0] && y(&pair, 1) >= y(&pair, 0) + notch(&model));
        assert!(boxes(&pair.edges[1], &model).iter().all(|rect| !meets(rect, &first, 0.0)) && boxes(&pair.edges[0], &model).iter().all(|rect| !meets(rect, &second, 0.0)));
        assert_eq!(y(&pair, 2), second[3] + room + half);
    }

    #[test]
    fn no_step_outside_a_block_lies_in_its_frame() {
        // Blocks over made-up steps: two apart, and one around another.
        let containers = r#"{"id":"one","contains":["s2","s3","s4"]},{"id":"two","label":"opt: a title","contains":["s6"]},{"id":"out","contains":["s9","in","s13"]},{"id":"in","contains":["s10","s11","s12"]}"#;
        let settings = Settings::for_tests();
        let model = &settings.sequence;
        let room = model.step_top_pixels - 0.01;
        for seed in 1..=40 {
            let geometry = made_up_with(seed, 2 + seed as usize % 6, 18, containers, &settings);
            // The arrows keep the order of the steps, a hook counted from its lower arm.
            for pair in geometry.edges.windows(2) {
                assert!(pair[1].points[0][1] >= pair[0].points[pair[0].points.len() - 1][1] + notch(model), "seed {seed} {}", pair[1].id);
            }
            for frame in geometry.frames.iter().filter(|frame| !frame.steps.is_empty()) {
                let rect = frame.area();
                let last = geometry.edges.iter().rposition(|edge| frame.steps.contains(&edge.id)).unwrap();
                for (index, edge) in geometry.edges.iter().enumerate().filter(|(_, edge)| !frame.steps.contains(&edge.id)) {
                    // Neither the label nor the arrow of a step outside meets the frame: no arrow lies between
                    // its borders within its width. What comes after the block keeps the room of a step from
                    // the frame, sideways and below.
                    let apart = if index > last { [rect[0] - room, rect[1], rect[2] + room, rect[3] + room] } else { rect };
                    for own in boxes(edge, model) {
                        assert!(!meets(&own, &apart, 0.0), "seed {seed} {} in {}: {own:?} {rect:?}", edge.id, frame.id);
                    }
                }
            }
        }
    }

    #[test]
    fn a_label_stands_at_one_gap_above_its_arrow_whatever_pushes_the_step() {
        let long = "a label long enough to wrap onto the second line and then onto the third line of the step";
        let relations = format!(
            r#"{{"from":"a","to":"b","label":"asks","technology":"gRPC","signal":"what","reply":"ok"}},{{"from":"b","to":"c","label":"asks","reply":""}},{{"from":"b","to":"a","label":"{long}","reply":["yes","no"]}},{{"from":"a","to":"a","label":"thinks"}},{{"id":"in","from":"a","to":"c","label":"inside a block","signal":"go"}},{{"from":"c","to":"a","label":"after"}}"#
        );
        let nodes = r#""nodes":[{"id":"a","name":"A"},{"id":"b","name":"B"},{"id":"c","name":"C"}],"containers":[{"id":"block","label":"opt: a block","contains":["in"]}]"#;
        let spec = |style: &str| spec_from_json(&format!(r#"{{"kind":"sequence",{style}{nodes},"relations":[{relations}]}}"#));
        let gaps = |spec: &DiagramSpec, settings: &Settings| -> Vec<f64> {
            let geometry = build_sequence(spec, "hash", &sequence_sizes(spec, settings), settings).unwrap();
            let steps = geometry.edges.iter().filter(|edge| edge.from != edge.to);
            steps.map(|edge| edge.points[0][1] - edge.label.as_ref().unwrap().text_box.area()[3]).collect()
        };
        let settings = Settings::for_tests();
        let model = settings.sequence.clone();
        let gap = model.label_gap_pixels;
        // In a round every label stands at the gap of a label above its arrow: a step with a word of a reply, a
        // step pushed lower by a label, by a hook, by the title of a block or by the room of a word above it.
        let signals = r#""style":{"animation":"on"},"#;
        assert_eq!(gaps(&spec(signals), &settings), [gap; 5]);
        assert_eq!(gaps(&spec(""), &settings), [gap; 5]);
        // The word of a reply rides under the line, where the word of a signal does, in the turn after it.
        let geometry = build_sequence(&spec(signals), "hash", &sequence_sizes(&spec(signals), &settings), &settings).unwrap();
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        assert!(svg.contains(r#"<text x="0" y="11.5">ok</text>"#) && svg.contains(r#"<text x="0" y="11.5">what</text>"#), "{svg}");
        assert!(!svg.contains(r#"<text x="0" y="-7">"#));
        // The room of a word keeps the gap of a label, not the room of a step: the label under an arrow with a
        // word stands closer than the room of a step would put it, and the border of a block under a word too.
        let (first, second) = (&geometry.edges[0], &geometry.edges[2]);
        let word_low = first.points[0][1] + gap + model.reply_word_room_pixels;
        assert_eq!(second.label.as_ref().unwrap().text_box.area()[1], word_low + gap);
        let (block, inside) = (geometry.frames.iter().find(|frame| frame.id == "block").unwrap(), &geometry.edges[4]);
        assert_eq!(block.y + block.height, inside.points[0][1] + gap + model.reply_word_room_pixels + gap);
    }

    #[test]
    fn a_sequence_wraps_a_name_where_another_kind_widens_the_node() {
        let settings = Settings::for_tests();
        let nodes = r#""nodes":[{"id":"a","name":"Harbour master office","description":"keeps the berths"},{"id":"b","name":"Hypernavigation"},{"id":"c","name":"Dock","description":"loads the hold and clears the pad for the next freighter"}]"#;
        let relations = r#""relations":[{"from":"a","to":"b"},{"from":"b","to":"c"}]"#;
        let sequence = spec_from_json(&format!(r#"{{"kind":"sequence",{nodes},{relations}}}"#));
        let sizes = sequence_sizes(&sequence, &settings);
        let geometry = build_sequence(&sequence, "hash", &sizes, &settings).unwrap();
        let [a, b, c] = &geometry.nodes[..] else { panic!() };
        // The names fit the smallest width of a sequence: one on two lines of about one width at the full font,
        // one — a single word — at a smaller font, no smaller than the model lets it be. A description under a
        // name of two lines has two lines; under a name of one line, three.
        assert_eq!(a.width, settings.sequence.node_width_min_pixels);
        assert_eq!((a.name.text.as_str(), a.name.size), ("Harbour\nmaster office", text::NODE_NAME_FONT.preferred));
        assert_eq!(b.name.text, "Hypernavigation");
        assert!(b.name.size < text::NODE_NAME_FONT.preferred && b.name.size >= settings.sequence.node_name_font_min_pixels);
        assert_eq!(c.description.as_ref().unwrap().text.lines().count(), 3);
        assert!(sizes.too_long.names.is_empty() && sizes.too_long.descriptions.is_empty());
        // The same nodes in a diagram of another kind: every name on one line at the full font, in wider nodes.
        let other = spec_from_json(&format!(r#"{{{nodes},{relations}}}"#));
        let plain = RailSizes::new(&other, &settings.sizes, &settings.tags, &settings.grid);
        assert_eq!(plain.name_fit, text::NAME_ON_ONE_LINE);
        assert!(plain.node_width_pixels > a.width);
        // With the rule of other kinds a sequence widens its nodes as they do, from its own smallest width.
        let mut one_line = settings.clone();
        one_line.sequence.node_name_lines = 1;
        one_line.sequence.node_name_font_min_pixels = text::NODE_NAME_FONT.preferred;
        let wide = build_sequence(&sequence, "hash", &sequence_sizes(&sequence, &one_line), &one_line).unwrap();
        assert!(wide.nodes[0].width > a.width && wide.nodes[0].name.text == "Harbour master office");
        assert_eq!(wide.nodes[0].name.size, text::NODE_NAME_FONT.preferred);
        // A name of two lines stands only over a description that fits the two lines left: a longer one keeps
        // the name on one line and widens the nodes.
        let long = spec_from_json(
            r#"{"kind":"sequence","nodes":[{"id":"a","name":"Harbour master office","description":"keeps the berths and the tides and every single crate of the port"}],"relations":[{"from":"a","to":"a"}]}"#,
        );
        let node = &build_sequence(&long, "hash", &sequence_sizes(&long, &settings), &settings).unwrap().nodes[0];
        assert!(node.width > a.width && node.name.text.lines().count() == 1 && !node.description.as_ref().unwrap().text.ends_with('…'));
    }

    #[test]
    fn a_corner_is_drawn_inside_the_unchanged_border() {
        let geometry = drawn(
            r##"{"kind":"sequence","nodes":[{"id":"a","name":"A","type":"api","corner":"auto"},{"id":"b","name":"B","corner":"empty"},
            {"id":"c","name":"C","corner":"#e11d48"},{"id":"d","name":"D"}],"relations":[{"from":"a","to":"b"},{"from":"c","to":"d"}]}"##,
        );
        let settings = Settings::for_tests();
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let group = |id: &str| {
            let start = svg.find(&format!(r#"<g id="node-{id}""#)).unwrap();
            svg[start..start + svg[start..].find("</g>").unwrap()].to_string()
        };
        // The fill takes the stroke colour of the type, the canvas colour or the given colour; the hypotenuse is
        // always in the stroke colour of the type. A node without a corner draws none.
        let (a, b, c) = (group("a"), group("b"), group("c"));
        assert!(a.contains(r#"class="t-api"/><path d="M"#) && a.contains(r#"class="node-corner s-api" stroke-width="1.5""#), "{a}");
        assert!(b.contains(r#"class="c-canvas"/>"#) && b.contains(r#"class="node-corner s-backend""#), "{b}");
        assert!(c.contains(r##"fill="#e11d48"/>"##) && c.contains("node-corner"), "{c}");
        assert!(!group("d").contains("node-corner"));
        // The hypotenuse runs at 45° from the right side to the bottom side, its legs as long as the setting.
        let node = geometry.nodes.iter().find(|node| node.id == "a").unwrap();
        let (right, bottom, cut) = (node.x + node.width, node.y + node.height, settings.render.node_corner_pixels);
        let line = format!("M {} {} L {} {}", right, bottom - cut, right - cut, bottom);
        assert!(a.contains(&format!(r#"<path d="{line}" class="node-corner"#)), "{a}");
    }

    /// The look of a sequence by its model: a dashed step takes the dash of the model; a frame of a type the model
    /// names fills at its own share, and so do the plate layers of a label inside it; every frame has the outline of
    /// the model. With the dash of the style sheet, the plain outline and no type named none of it is written.
    #[test]
    fn a_sequence_draws_its_frames_and_dashed_steps_by_its_model() {
        let long = "a long answer that has to cross all the trunks because no gap between two of them holds it without many more lines";
        let geometry = drawn(&format!(
            r#"{{"kind":"sequence","nodes":[{{"id":"a","name":"A"}},{{"id":"b","name":"B"}},{{"id":"c","name":"C"}}],
            "containers":[{{"id":"alt","label":"alt","type":"condition","contains":["back"]}}],
            "relations":[{{"from":"a","to":"c","label":"asks"}},{{"id":"back","from":"c","to":"a","label":"{long}","line":"dashed"}}]}}"#
        ));
        let mut settings = Settings::for_tests();
        let draw = |settings: &Settings| crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        let part = |svg: &str, start: &str| {
            let at = svg.find(start).unwrap();
            svg[at..at + svg[at..].find("/>").unwrap()].to_string()
        };
        let (svg, model) = (draw(&settings), &settings.sequence);
        let ([dash, gap], fill) = (model.step_dash_pixels, model.frame_fill_opacity["condition"]);
        assert!(part(&svg, r#"<path data-edge-from="c""#).contains(&format!(r#" style="stroke-dasharray:{dash},{gap}""#)), "{svg}");
        let outline = format!(r#"stroke-width="{}" stroke-opacity="{}""#, model.frame_width_pixels, model.frame_opacity);
        let frame = part(&svg, r#"<path data-frame-id="alt""#);
        assert!(frame.ends_with(&format!(r#"class="c-condition" fill-opacity="{fill}" {outline}"#)), "{frame}");
        assert!(part(&svg, r#"<rect data-frame-id="alt""#).ends_with(&format!(r#"class="c-condition" fill-opacity="{fill}" stroke-width="0""#)), "{svg}");
        let model = &mut settings.sequence;
        (model.step_dash_pixels, model.frame_width_pixels, model.frame_opacity) = ([5.0, 4.0], 1.0, 1.0);
        model.frame_fill_opacity.clear();
        let (svg, fill) = (draw(&settings), settings.render.container_fill_opacity);
        assert!(!part(&svg, r#"<path data-edge-from="c""#).contains("style="));
        assert!(part(&svg, r#"<path data-frame-id="alt""#).ends_with(&format!(r#"class="c-condition" fill-opacity="{fill}" stroke-width="1""#)));
        assert!(part(&svg, r#"<rect data-frame-id="alt""#).ends_with(&format!(r#"class="c-condition" fill-opacity="{fill}" stroke-width="0""#)));
    }

    #[test]
    fn a_trunk_lies_in_the_group_of_its_node_under_the_steps() {
        let geometry = drawn(
            r#"{"kind":"sequence","style":{"animation":"on"},"nodes":[{"id":"a","name":"A","href":"docs/a.html"},{"id":"b","name":"B"}],
            "relations":[{"from":"a","to":"b","label":"asks","href":"docs/asks.html"},{"from":"b","to":"b","label":"thinks","signal":"hm"}]}"#,
        );
        let settings = Settings::for_tests();
        let svg = crate::drawing::svg::render_svg(&geometry, &crate::project::IconFolder::new(None), &settings.render, &settings.sequence);
        // The group of a node opens, and its trunk is its first element: the rules that dim and light a node
        // reach the trunk. The line of the trunk does not catch the pointer; a wide line over it, not seen, does,
        // and so do the bars: the pointer on them is the pointer on the node.
        for id in ["a", "b"] {
            let group = svg.find(&format!(r#"<g id="node-{id}""#)).unwrap();
            let trunk = svg.find(&format!(r#"<path data-trunk-of="{id}""#)).unwrap();
            let end = group + svg[group..].find("</g>").unwrap();
            assert!(group < trunk && trunk < end, "{id}");
            assert!(svg[trunk..].starts_with(&format!(r#"<path data-trunk-of="{id}" d="M"#)));
            let line = &svg[trunk..trunk + svg[trunk..].find("/>").unwrap()];
            // Solid and faint, under the bars too.
            assert!(line.contains(r#"pointer-events="none""#) && !line.contains("line-"), "{line}");
            assert!(line.contains(&format!(r#"stroke-opacity="{}""#, settings.sequence.trunk_opacity)), "{line}");
            let hit = &svg[trunk + line.len() + 2..];
            assert!(hit.starts_with(r#"<path d="M"#) && hit[..hit.find("/>").unwrap()].contains(r#"stroke="transparent" stroke-width="10" fill="none" pointer-events="stroke""#));
            let bar = svg.find(&format!(r#"<rect data-bar-of="{id}""#)).unwrap();
            assert!(trunk < bar && bar < end && !svg[bar..bar + svg[bar..].find("/>").unwrap()].contains("pointer-events"));
        }
        // The nodes with their trunks are drawn before the steps. The link of a node is inside its group, around
        // the box alone: the trunk and the bars stand before it, outside it, and keep the plain cursor. The link
        // of a step wraps its rail and its label.
        assert!(svg.find("<!-- Nodes -->").unwrap() < svg.find("<!-- Relations -->").unwrap());
        assert!(!svg.contains(r#"class="diagram-link"><g id="node-a""#));
        let (group, link) = (svg.find(r#"<g id="node-a""#).unwrap(), svg.find(r#"<a href="docs/a.html" target="_top" class="diagram-link"><path d="#).unwrap());
        let (trunk, bar) = (svg.find(r#"<path data-trunk-of="a""#).unwrap(), svg.find(r#"<rect data-bar-of="a""#).unwrap());
        let closes = link + svg[link..].find("</a>\n  </g>").unwrap();
        assert!(group < trunk && trunk < bar && bar < link && !svg[link..closes].contains("data-node-id"));
        assert_eq!(svg[group..link].matches(r#" style="cursor:default""#).count(), 2);
        assert!(!svg[svg.find(r#"<g id="node-b""#).unwrap()..].contains("cursor:default"));
        // A trunk is solid whether the bars are drawn or not.
        let mut plain = geometry.clone();
        plain.style.activations = crate::spec::Activations::Off;
        let look = Settings::for_tests();
        let draw = |geometry: &GeometryFile| crate::drawing::svg::render_svg(geometry, &crate::project::IconFolder::new(None), &look.render, &look.sequence);
        let trunk_of = |svg: &str| {
            let start = svg.find(r#"<path data-trunk-of="a""#).unwrap();
            svg[start..start + svg[start..].find("/>").unwrap()].to_string()
        };
        assert_eq!(trunk_of(&draw(&plain)), trunk_of(&draw(&geometry)));
        // The word of a loop: above the upper arm, inside the hook on the upright piece, under the lower arm.
        let word = svg.find(">hm<animateTransform").unwrap();
        let values = &svg[word..word + svg[word..].find("keyTimes").unwrap()];
        assert!(values.contains(r#"values="0,-7;0,-7;-"#) && values.contains(r#";0,11.5;0,11.5""#), "{values}");
    }
}
