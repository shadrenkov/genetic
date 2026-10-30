//! Relation hints: the text of a hint with its marked words, its lines, and the place of its block.
//! The place is a pure function over rectangles: the caller gives every size in its own units.

use crate::files::{HintRule, HintSpan};
use crate::text;

/// Rectangle: left, top, right, bottom.
pub type Rect = [f64; 4];

/// Paragraphs of a hint as characters, each with its mark. An empty line separates paragraphs, a single line
/// break is a space; `<b>…</b>` marks words. Any other `<` is an error.
pub fn parse(hint: &str) -> Result<Vec<Vec<(char, bool)>>, String> {
    let mut marked = Vec::new();
    let (mut mark, mut rest) = (false, hint);
    while let Some(character) = rest.chars().next() {
        if character == '<' {
            let tag = if mark { "</b>" } else { "<b>" };
            rest = rest.strip_prefix(tag).ok_or_else(|| {
                format!(
                    "hint: \"{}\" — only <b>…</b> marks words, and a mark holds no other mark",
                    rest.chars().take(12).collect::<String>()
                )
            })?;
            mark = !mark;
            continue;
        }
        marked.push((character, mark));
        rest = &rest[character.len_utf8()..];
    }
    if mark {
        return Err("hint: <b> is not closed".to_string());
    }
    let mut paragraphs: Vec<Vec<(char, bool)>> = vec![Vec::new()];
    for line in marked.split(|&(character, _)| character == '\n') {
        let paragraph = paragraphs.last_mut().unwrap();
        if !line.iter().all(|(character, _)| character.is_whitespace()) {
            if !paragraph.is_empty() {
                paragraph.push((' ', false));
            }
            paragraph.extend_from_slice(line);
        } else if !paragraph.is_empty() {
            paragraphs.push(Vec::new());
        }
    }
    paragraphs.retain(|paragraph| !paragraph.is_empty());
    if paragraphs.is_empty() {
        return Err("hint is empty".to_string());
    }
    Ok(paragraphs)
}

/// Lines of a hint wrapped by words to `width` characters; an empty line stands between paragraphs.
/// A word longer than a line stays whole.
pub fn wrap(paragraphs: &[Vec<(char, bool)>], width: usize) -> Vec<Vec<HintSpan>> {
    let units = |characters: &[(char, bool)]| {
        text::text_width_units(&characters.iter().map(|&(character, _)| character).collect::<String>())
    };
    let mut lines = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        if index > 0 {
            lines.push(Vec::new());
        }
        let mut line: Vec<(char, bool)> = Vec::new();
        for word in paragraph
            .split(|(character, _)| character.is_whitespace())
            .filter(|word| !word.is_empty())
        {
            if !line.is_empty() && units(&line) + 1 + units(word) > width {
                lines.push(spans(&std::mem::take(&mut line)));
            }
            if let Some(&(_, mark)) = line.last() {
                // A space inside a marked run is marked too: the run stays one piece.
                line.push((' ', mark && word[0].1));
            }
            line.extend_from_slice(word);
        }
        lines.push(spans(&line));
    }
    lines
}

fn spans(line: &[(char, bool)]) -> Vec<HintSpan> {
    let mut spans: Vec<HintSpan> = Vec::new();
    for &(character, mark) in line {
        match spans.last_mut() {
            Some(span) if span.mark == mark => span.text.push(character),
            _ => spans.push(HintSpan { text: character.to_string(), mark }),
        }
    }
    spans
}

/// Point halfway along a polyline.
pub fn middle(points: &[[f64; 2]]) -> [f64; 2] {
    let length = |pair: &[[f64; 2]]| (pair[1][0] - pair[0][0]).abs() + (pair[1][1] - pair[0][1]).abs();
    let mut left = points.windows(2).map(length).sum::<f64>() / 2.0;
    for pair in points.windows(2) {
        let piece = length(pair);
        if piece >= left && piece > 0.0 {
            let share = left / piece;
            return [
                pair[0][0] + (pair[1][0] - pair[0][0]) * share,
                pair[0][1] + (pair[1][1] - pair[0][1]) * share,
            ];
        }
        left -= piece;
    }
    points.first().copied().unwrap_or_default()
}

/// What the mark of a hint keeps away from on its line, in the caller's units.
pub struct SignRoom<'a> {
    /// Lines of the other relations: a crossing, a shared trunk or a line that runs close by.
    pub others: &'a [Vec<[f64; 2]>],
    /// Rectangles the mark does not stand in: the label of the relation with a little room.
    pub avoid: &'a [Rect],
    /// Room kept from the two ends of the line, from the start of a rounded corner and from another line.
    pub end: f64,
    pub bend: f64,
    pub other: f64,
    /// Reach of a rounded corner from its vertex along a long piece; half of a shorter piece.
    pub corner: f64,
    /// Step between the points tried.
    pub step: f64,
}

/// Places of the mark of a hint on the line of its relation: the points that keep the room, the nearest to
/// `beside` — the centre of the label, or the middle of the line — first. The mark never stands on a bend or a
/// crossing or near them; it moves along the line to another piece rather than break that. A line with no such
/// point gives the point with the most room alone, and `false`.
pub fn sign_places(points: &[[f64; 2]], beside: [f64; 2], room: &SignRoom) -> (Vec<[f64; 2]>, bool) {
    let size = |pair: &[[f64; 2]]| (pair[1][0] - pair[0][0]).abs() + (pair[1][1] - pair[0][1]).abs();
    let sizes: Vec<f64> = points.windows(2).map(size).collect();
    let length: f64 = sizes.iter().sum();
    // Where each bend starts and ends along the line: its vertex and the reach of its rounded corner.
    let mut bends = Vec::new();
    let mut along = 0.0;
    for index in 1..sizes.len() {
        along += sizes[index - 1];
        bends.push((along, room.corner.min(sizes[index - 1] / 2.0).min(sizes[index] / 2.0)));
    }
    let to_piece = |point: [f64; 2], pair: &[[f64; 2]]| {
        let (across, down) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
        let span = across * across + down * down;
        let share = if span > 0.0 { (((point[0] - pair[0][0]) * across + (point[1] - pair[0][1]) * down) / span).clamp(0.0, 1.0) } else { 0.0 };
        (point[0] - pair[0][0] - across * share).hypot(point[1] - pair[0][1] - down * share)
    };
    let inside = |point: [f64; 2], rect: &Rect| point[0] > rect[0] && point[0] < rect[2] && point[1] > rect[1] && point[1] < rect[3];
    // Room left at a point after what must be kept: negative when the point is too close to something.
    let slack = |point: [f64; 2], at: f64| {
        let ends = at.min(length - at) - room.end;
        let bend = bends.iter().map(|&(vertex, reach)| (at - vertex).abs() - reach - room.bend).fold(f64::INFINITY, f64::min);
        let other = room.others.iter().flat_map(|line| line.windows(2)).map(|pair| to_piece(point, pair) - room.other).fold(f64::INFINITY, f64::min);
        ends.min(bend).min(other)
    };
    let mut kept: Vec<(f64, [f64; 2])> = Vec::new();
    let mut roomiest: Option<(f64, [f64; 2])> = None;
    let mut start = 0.0;
    for (pair, &piece) in points.windows(2).zip(&sizes) {
        let count = (piece / room.step).floor() as usize;
        for index in 0..=count {
            let share = if piece > 0.0 { index as f64 * room.step / piece } else { 0.0 };
            let point = [pair[0][0] + (pair[1][0] - pair[0][0]) * share, pair[0][1] + (pair[1][1] - pair[0][1]) * share];
            if room.avoid.iter().any(|rect| inside(point, rect)) {
                continue;
            }
            let left = slack(point, start + piece * share);
            if left >= 0.0 {
                kept.push(((point[0] - beside[0]).hypot(point[1] - beside[1]), point));
            }
            if roomiest.is_none_or(|(most, _)| left > most) {
                roomiest = Some((left, point));
            }
        }
        start += piece;
    }
    if kept.is_empty() {
        return (vec![roomiest.map_or_else(|| middle(points), |(_, point)| point)], false);
    }
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    (kept.into_iter().map(|(_, point)| point).collect(), true)
}

/// What the leader of a hint keeps to.
pub struct LeaderRoom<'a> {
    /// The inside of the block, the label and the nodes: no way through them.
    pub core: Rect,
    pub blocked: &'a [Rect],
    /// The relation's own line: the leader neither runs beside it nor comes back across it.
    pub line: &'a [[f64; 2]],
    /// No piece of the leader is shorter, nor the whole leader longer.
    pub least: f64,
    pub most: f64,
    /// What a break adds to the length when ways are compared: a straight leader wins over a shorter broken one.
    pub turn: f64,
}

/// Leader of a hint block, as on a drawing: from `start` — the mark of the hint on the relation's line — to one
/// of `targets`, points of a rule of the block, straight or with one break at 45°. It comes to a shelf from
/// above and to a bar from the left, and its last piece never lies along the rule. Every piece is at least
/// `least` long: a shorter one reads as a crooked line, not as a piece. The cheapest way wins — its length and
/// what a break adds; `None` when every way is refused.
pub fn leader(start: [f64; 2], targets: &[([f64; 2], HintRule)], room: &LeaderRoom) -> Option<(f64, Vec<[f64; 2]>, HintRule)> {
    let inside = |point: [f64; 2], rect: Rect| point[0] > rect[0] && point[0] < rect[2] && point[1] > rect[1] && point[1] < rect[3];
    // The relation's own line counts from a little way off the start, where the leader has left it.
    let on_line = |point: [f64; 2]| {
        (point[0] - start[0]).hypot(point[1] - start[1]) > 9.0
            && room.line.windows(2).any(|pair| {
                let (low, high) = ([pair[0][0].min(pair[1][0]), pair[0][1].min(pair[1][1])], [pair[0][0].max(pair[1][0]), pair[0][1].max(pair[1][1])]);
                inside(point, [low[0] - 4.5, low[1] - 4.5, high[0] + 4.5, high[1] + 4.5])
            })
    };
    let crosses = |way: &[[f64; 2]]| {
        way.windows(2).any(|pair| {
            let steps = ((pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]) / 2.0).ceil().max(1.0) as usize;
            (0..=steps).any(|index| {
                let share = index as f64 / steps as f64;
                let point = [pair[0][0] + (pair[1][0] - pair[0][0]) * share, pair[0][1] + (pair[1][1] - pair[0][1]) * share];
                inside(point, room.core) || room.blocked.iter().any(|&rect| inside(point, rect)) || on_line(point)
            })
        })
    };
    let mut best: Option<(f64, Vec<[f64; 2]>, HintRule)> = None;
    for &(target, rule) in targets {
        let (across, down) = (target[0] - start[0], target[1] - start[1]);
        let toward = if rule == HintRule::Top { down } else { across };
        let slant = across.abs().min(down.abs());
        let (slanted, straight) = (slant * std::f64::consts::SQRT_2, across.abs() + down.abs() - 2.0 * slant);
        let (has_slant, has_straight) = (slanted > 0.01, straight > 0.01);
        if toward <= 0.01 || (has_slant && slanted < room.least) || (has_straight && straight < room.least) {
            continue;
        }
        let cost = slanted + straight + if has_slant && has_straight { room.turn } else { 0.0 };
        if cost > room.most || best.as_ref().is_some_and(|(least, ..)| cost >= *least) {
            continue;
        }
        // A straight piece that runs along the rule cannot arrive at it: it goes first and the slant arrives.
        let along_rule = has_straight && ((across.abs() > down.abs()) == (rule == HintRule::Top));
        let first = [start[0] + slant * across.signum(), start[1] + slant * down.signum()];
        let second = [target[0] - slant * across.signum(), target[1] - slant * down.signum()];
        let ways = [(!along_rule).then(|| vec![start, first, target]), (has_slant || !along_rule).then(|| vec![start, second, target])];
        if let Some(mut way) = ways.into_iter().flatten().find(|way| !crosses(way)) {
            way.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01);
            best = Some((cost, way, rule));
        }
    }
    best
}

/// Where a hint block may go.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    /// The block lies inside.
    pub bounds: Rect,
    /// What the block must not cover, each with its clearance already added.
    pub forbidden: &'a [Rect],
    /// What the block wants to be beside: the label of the relation or the middle of its line.
    pub anchor: Rect,
    /// Clearance kept from the anchor by the places aligned to it.
    pub gap: f64,
    /// The mark of the hint on the line, and how far after it the places that hang by it start: under the mark
    /// or to the right of it, where the leader comes down onto a shelf or across onto a bar.
    pub sign: [f64; 2],
    pub lead: f64,
    /// What the leader from the mark to a block at a place costs; `None` when no way is free.
    pub way: &'a dyn Fn(Rect) -> Option<f64>,
    /// The farthest distance from the anchor that still counts as beside it.
    pub near: f64,
    /// Step of the scan over the picture.
    pub step: f64,
}

/// How a place was found: beside the anchor; anywhere free; with a shape other than the first; nowhere free —
/// the place of the least overlap.
pub const LEVEL_BESIDE: u8 = 0;
pub const LEVEL_ANYWHERE: u8 = 1;
pub const LEVEL_OTHER_SHAPE: u8 = 2;
pub const LEVEL_OVERLAP: u8 = 3;

/// Free place of a hint block: the index of the size taken from `sizes` (width and height, the wanted one
/// first), the rectangle and the level. The place nearest to the anchor wins, below it rather than beside it and
/// beside rather than above; another shape beside the anchor is taken before the wanted shape far from it.
/// With `led`, only a place the leader reaches counts, and a short straight leader wins over a nearer place.
pub fn place(sizes: &[[f64; 2]], scene: &Scene, led: bool) -> Option<(usize, Rect, u8)> {
    for beside in [true, false] {
        let free = |rect: Rect| {
            let fits = !scene.forbidden.iter().any(|&other| overlaps(rect, other));
            (fits && (!beside || distance(rect, scene.anchor) <= scene.near)).then(|| nearness(rect, scene))
        };
        for (index, &size) in sizes.iter().enumerate() {
            if let Some((_, rect)) = best(size, scene, &free, led.then_some(scene.way)) {
                let level = match (index, beside) {
                    (0, true) => LEVEL_BESIDE,
                    (0, false) => LEVEL_ANYWHERE,
                    _ => LEVEL_OTHER_SHAPE,
                };
                return Some((index, rect, level));
            }
        }
    }
    None
}

/// Nothing is free: the place of the least covered area among the shapes that fit the picture, then the nearest.
pub fn least_covered(sizes: &[[f64; 2]], scene: &Scene) -> (usize, Rect) {
    let covered = |rect: Rect| {
        let area: f64 = scene.forbidden.iter().map(|&other| overlap(rect, other)).sum();
        Some(area + nearness(rect, scene) / 1000.0)
    };
    let least = sizes
        .iter()
        .enumerate()
        .filter_map(|(index, &size)| best(size, scene, &covered, None).map(|(cost, rect)| (cost, index, rect)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let [x0, y0, ..] = scene.bounds;
    least.map_or((0, [x0, y0, x0 + sizes[0][0], y0 + sizes[0][1]]), |(_, index, rect)| (index, rect))
}

/// The cheapest place of a block inside the bounds: a scan by the step plus the places aligned to the anchor and
/// to the mark. `way` adds the cost of the leader and drops the places it does not reach; it is asked only while
/// a place can still win: the places go by their cost without it.
fn best(size: [f64; 2], scene: &Scene, cost: &dyn Fn(Rect) -> Option<f64>, way: Option<&dyn Fn(Rect) -> Option<f64>>) -> Option<(f64, Rect)> {
    let [width, height] = size;
    let (bounds, anchor, gap) = (scene.bounds, scene.anchor, scene.gap);
    let along = |low: f64, high: f64, aligned: [f64; 7]| -> Vec<f64> {
        let count = ((high - low) / scene.step).floor().max(0.0) as usize;
        (0..=count)
            .map(|index| low + index as f64 * scene.step)
            .chain(aligned)
            .filter(|&value| value >= low && value <= high)
            .collect()
    };
    let aligned = |axis: usize, size: f64| {
        let (low, high) = (anchor[axis], anchor[axis + 2]);
        let sign = scene.sign[axis];
        [(low + high - size) / 2.0, sign + scene.lead, sign - size / 2.0, high + gap, low - gap - size, low, high - size]
    };
    let xs = along(bounds[0], bounds[2] - width, aligned(0, width));
    let ys = along(bounds[1], bounds[3] - height, aligned(1, height));
    let mut places: Vec<(f64, Rect)> = ys
        .iter()
        .flat_map(|&y| xs.iter().map(move |&x| [x, y, x + width, y + height]))
        .filter_map(|rect| cost(rect).map(|cost| (cost, rect)))
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(way) = way else {
        return places.first().copied();
    };
    let mut best: Option<(f64, Rect)> = None;
    for (cost, rect) in places {
        if best.is_some_and(|(least, _)| cost >= least) {
            break;
        }
        if let Some(cost) = way(rect).map(|more| cost + more).filter(|&cost| best.is_none_or(|(least, _)| cost < least)) {
            best = Some((cost, rect));
        }
    }
    best
}

/// Cost of a free place: the distance to the anchor, a handicap for a place beside the anchor and a larger one
/// for a place above it, and a little for centres that do not line up.
fn nearness(rect: Rect, scene: &Scene) -> f64 {
    let anchor = scene.anchor;
    let handicap = if rect[1] >= anchor[3] {
        0.0
    } else if rect[3] <= anchor[1] {
        scene.near / 2.0
    } else {
        scene.near / 4.0
    };
    let off_centre = (rect[0] + rect[2] - anchor[0] - anchor[2]).abs() + (rect[1] + rect[3] - anchor[1] - anchor[3]).abs();
    distance(rect, anchor) + handicap + off_centre / 40.0
}

/// Gap between two rectangles; 0 when they touch or overlap.
fn distance(a: Rect, b: Rect) -> f64 {
    let across = (b[0] - a[2]).max(a[0] - b[2]).max(0.0);
    let down = (b[1] - a[3]).max(a[1] - b[3]).max(0.0);
    across.hypot(down)
}

/// Area two rectangles share.
pub(crate) fn overlap(a: Rect, b: Rect) -> f64 {
    let width = a[2].min(b[2]) - a[0].max(b[0]);
    let height = a[3].min(b[3]) - a[1].max(b[1]);
    if width > 0.0 && height > 0.0 { width * height } else { 0.0 }
}

/// Two rectangles share some area; touching edges do not count.
pub(crate) fn overlaps(a: Rect, b: Rect) -> bool {
    overlap(a, b) > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paragraphs_and_marks() {
        let paragraphs = parse("one <b>two</b>\nthree\n\nfour").unwrap();
        assert_eq!(paragraphs.len(), 2);
        let lines = wrap(&paragraphs, 9);
        let texts: Vec<String> = lines
            .iter()
            .map(|line| line.iter().map(|span| span.text.as_str()).collect())
            .collect();
        assert_eq!(texts, ["one two", "three", "", "four"]);
        assert!(lines[0][1].mark && !lines[0][0].mark);
        assert!(parse("a <i>b</i>").is_err());
        assert!(parse("a <b>b").is_err());
        assert!(parse("<b>a <b>b</b></b>").is_err());
        assert!(parse(" \n ").is_err());
    }

    #[test]
    fn the_mark_keeps_off_bends_crossings_and_ends() {
        let line = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
        let crossing = vec![vec![[30.0, -50.0], [30.0, 50.0]]];
        let room = |others: &'static [Vec<[f64; 2]>]| SignRoom { others, avoid: &[], end: 18.0, bend: 10.0, other: 10.0, corner: 12.0, step: 2.0 };
        // Beside the bend the nearest point is the bend itself: the mark stops where the room ends, the reach of
        // the corner and the room after it away from the vertex.
        let (points, kept) = sign_places(&line, [100.0, 0.0], &room(&[]));
        let from_bend = (points[0][0] - 100.0).abs() + points[0][1].abs();
        assert!(kept && (21.9..=24.1).contains(&from_bend));
        // A crossing at 30: the mark is at least 10 away from it.
        let others: &'static [Vec<[f64; 2]>] = Box::leak(Box::new(crossing));
        let (points, kept) = sign_places(&line, [30.0, 0.0], &room(others));
        assert!(kept && (points[0][0] - 30.0).abs() >= 9.99 && points[0][1] == 0.0);
        // A line too short for any room: the point with the most of it, and no promise.
        assert!(!sign_places(&[[0.0, 0.0], [20.0, 0.0]], [10.0, 0.0], &room(&[])).1);
    }

    #[test]
    fn the_leader_comes_from_above_or_from_the_left_in_pieces_long_enough() {
        let room = LeaderRoom { core: [0.0, 0.0, 0.0, 0.0], blocked: &[], line: &[], least: 10.0, most: 200.0, turn: 14.0 };
        let length = |pair: &[[f64; 2]]| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
        // Straight down onto a shelf.
        let (_, way, rule) = leader([50.0, 0.0], &[([50.0, 30.0], HintRule::Top)], &room).unwrap();
        assert_eq!((way, rule), (vec![[50.0, 0.0], [50.0, 30.0]], HintRule::Top));
        // A shelf above the mark or a bar at its left is not reached; nor a rule a few pixels away.
        assert!(leader([50.0, 0.0], &[([50.0, -30.0], HintRule::Top), ([20.0, 0.0], HintRule::Left), ([50.0, 6.0], HintRule::Top)], &room).is_none());
        // A piece of three pixels is refused: the way with a short slant and the way with a short straight piece.
        assert!(leader([50.0, 0.0], &[([53.0, 40.0], HintRule::Top), ([90.0, 43.0], HintRule::Top)], &room).is_none());
        // A shelf far to the side: the level piece goes first, the slant comes down onto the rule.
        let (_, way, _) = leader([0.0, 0.0], &[([60.0, 20.0], HintRule::Top)], &room).unwrap();
        assert_eq!(way, vec![[0.0, 0.0], [40.0, 0.0], [60.0, 20.0]]);
        assert!(way.windows(2).all(|pair| length(pair) >= 10.0));
        // A bar below and to the right: the upright piece goes first, the slant arrives from the left.
        let (_, way, rule) = leader([0.0, 0.0], &[([20.0, 60.0], HintRule::Left)], &room).unwrap();
        assert_eq!((way, rule), (vec![[0.0, 0.0], [0.0, 40.0], [20.0, 60.0]], HintRule::Left));
    }

    #[test]
    fn places_a_block_below_its_anchor_or_steps_back() {
        let anchor = [100.0, 100.0, 160.0, 114.0];
        let scene = |bounds: Rect, forbidden: &'static [Rect]| Scene { bounds, forbidden, anchor, gap: 6.0, sign: [130.0, 117.0], lead: 10.0, way: &|_| Some(0.0), near: 40.0, step: 10.0 };
        let (index, rect, level) = place(&[[80.0, 40.0], [50.0, 60.0]], &scene([0.0, 0.0, 400.0, 300.0], &[[94.0, 94.0, 166.0, 120.0]]), true).unwrap();
        assert_eq!((index, level), (0, LEVEL_BESIDE));
        assert_eq!(rect, [90.0, 120.0, 170.0, 160.0]);
        // The whole picture is taken: no free place; the least overlap, never outside the bounds.
        let taken = scene([0.0, 0.0, 120.0, 120.0], &[[0.0, 0.0, 120.0, 120.0]]);
        assert!(place(&[[80.0, 40.0]], &taken, false).is_none());
        let (_, rect) = least_covered(&[[80.0, 40.0]], &taken);
        assert!(rect[0] >= 0.0 && rect[2] <= 120.0 && rect[1] >= 0.0 && rect[3] <= 120.0);
    }
}
