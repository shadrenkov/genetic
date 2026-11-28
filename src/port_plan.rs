//! The port plan (`routing.port_plan`): the places of the ends on every side of a node, set after the routing and
//! before the score, so the score sees them. One deterministic step, the same for every routing:
//!
//! - The ends at one port are one bundle: a fan's trunk, merged lines, the lanes of a multiport.
//! - The bundles of a side stand in the order of where their lines go — first those that turn toward the start of the
//!   side, the one that turns nearest outermost, then those straight on, then those that turn toward its end, the one
//!   that turns nearest outermost —, so no two lines leaving the side cross by their order.
//! - They stand evenly along the side: the bundle `i` of `n` at `(i + 1) / (n + 1)` of its length, rounded to a rail
//!   away from the middle, within the corners. A bundle held where it is — placed by an earlier side, pinned by a
//!   refused move, or fixed by the last step — keeps its place, and the others stand evenly in the room left them.
//! - A straight line between two facing sides moves whole: its far end follows to the same level, and holds there
//!   for its own side. A line with one jog to a facing side whose end stands already takes that end's level when the
//!   order and the room allow, so it runs straight and a fan's branch joins its trunk at one level.
//! - A band chain through a node — a band in at one side, a band of its look out of the opposite side — runs on one
//!   level with the straight lines it runs on along (`level_block`): an end takes the level of a chain end that stands
//!   already where it can stand, and the level it takes reaches the chain's ends on sides not placed yet where they
//!   reach it and their other ends still stand about it.
//!
//! A moved end slides the piece at its port along the side; the next piece lengthens or shortens. The routes are laid
//! anew by the rules of the routing (`Router::relay`); a side whose moved route breaks them, whose lines cross more
//! than before, or whose lines now join a trunk at two levels a rail or two apart (`Router::misaligned_forks`) keeps
//! the ends where the routing put them, and the plan is made again without it. Sides go in the order of their
//! bundles, the fewest first, then the shortest side, then by node and side: the plan moves bundles whole, so the same
//! routing gives the same plan wherever its ends stand.
//!
//! The picture's form of the plan takes a last step (`settle`) over what the rounds leave, by the full test against
//! what the plan has made (`try_moves`). First the side rule (`simpler_routes`): a line that bends more than it needs
//! takes a shorter route with fewer bends where one is free — straight between two sides of its nodes that face
//! each other, or with one bend, out of any side of one node and into any side of the other, at any level within the
//! corners (`obvious_routes`), the nearest to the middles of the sides first; or, for an end that jogs at its port, the
//! same route with that end slid to the level after the jog (`jog_slide`); or, for an end that turns along its side
//! past its node's corner, the same route with that end laid onto the side the turn faces (`corner_slide`). Free: its
//! cells free by the rules of the routing, no more crossings and frame borders and no further outside the author's
//! grid than its route, and the lines laid anew about it crossing no more and bending no more; a corner slide leaves no
//! label without a strict place. A way the full test refuses — a pair of sides, or a slide — is passed over at every
//! level, and the line's next way is tried. A line that runs on with a line of its fan from a port — the fan's trunk —
//! keeps its route, and so does a line of a bundle of one look at its port; lanes of other trunks part. Then the ends the eye
//! sees off their even places or off the level of their ties move, a side's together or a bundle alone, where the full
//! test holds.

use crate::router::{Route, Router};
use crate::slots::{Axis, BLOCKED, DOWN, LEFT, OPPOSITE_SIDE, RIGHT, STEP_X, STEP_Y, Side, UP, side_axis};
use std::collections::{BTreeMap, BTreeSet};

/// The rounds of the plan: each steps an end a rail back toward the routing's place, pins one or leaves out one side
/// more; past the last, the routing's ports as they were.
const ROUNDS: usize = 10;

/// The rails between a place and a corner of its side.
const CORNER_RAILS: i32 = 1;

/// The length of a piece at a side is far below this: the three ways a line goes stay apart in the rank.
const WAYS_APART: i32 = 1 << 20;

/// Two arrow prices this near are one: the rounding of the arithmetic.
const ARROW_TOLERANCE: f64 = 1e-9;

/// A place this near the middle between two rails is on it: the rounding of the arithmetic.
const HALF_RAIL_TOLERANCE: f64 = 1e-9;

/// How many labels find no strict place among the routes of a router — none, or only a relaxed one —, as the labels
/// are placed for the score (`evaluation::labels_missing`): a corner slide never leaves a label without one.
pub type Missing<'a> = &'a dyn Fn(&Router) -> usize;

/// A line of `obvious_routes`: its points and the sides of its two ends.
type ObviousRoute = (Vec<(i32, i32)>, [Side; 2]);

/// The obvious routes between two nodes (`obvious_routes`), by the nodes, source first: the node boxes stand still
/// through one run of the plan, so each pair is reckoned once.
type Obvious = BTreeMap<[usize; 2], Vec<ObviousRoute>>;

/// An end of a route: its relation and whether it is the source end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct End {
    edge: usize,
    source: bool,
}

/// A node and one of its sides.
type NodeSide = (usize, Side);


/// Ends that stand apart from the lines of other trunk groups at their port, each with the relation it shared a track
/// with (`shared_tracks`).
type Parted = BTreeMap<End, usize>;

/// The ends at one port of a side, placed as one.
#[derive(Debug, Clone)]
struct Bundle {
    /// The routing's place along the side, rails.
    place: i32,
    ends: Vec<End>,
    /// Where its lines go: the way most of them turn after the piece at the side (−1, 0 straight on or as many each way,
    /// 1) and the length of that piece.
    turn: i8,
    out: i32,
    /// Where its lines go after they run along the side: back toward its plane (−1), on away from it (1), or 0 — no
    /// further turn, or both ways. Of two bundles that turn the same way at the same length out — one track, parted —
    /// the line that turns back takes the inner track, and so the outer place.
    next: i8,
    /// How far its ends reach before and after the place along the side, rails: the reach of a band, the lanes the
    /// routing laid at the port.
    before: i32,
    after: i32,
    /// How far the lanes the routing laid at the port reach before and after the place, rails.
    lanes: (i32, i32),
    /// The reach of its widest band, rails; 0 for lines alone.
    band: i32,
    /// How far its ends reach before and after the place along the side as the picture draws them, half the gap to a
    /// neighbour's end with them, rails (`Router::end_extent`): two ends nearer touch.
    heads: (f64, f64),
    /// The place an earlier side set, or the routing's for an end that does not move.
    held: Option<i32>,
    /// Held where it stands because the last step cannot move it (`settle`): the others take their even places among
    /// all the bundles of the side about it, as though it stood at its own, where they keep clear of it.
    fixed: bool,
}

/// The point `index` of a route counted from one of its ends.
fn point_from(route: &Route, source: bool, index: usize) -> (i32, i32) {
    route.points[if source { index } else { route.points.len() - 1 - index }]
}

/// The length of the piece of a route at one of its ends, rails.
fn end_piece(route: &Route, source: bool) -> i32 {
    let (end, next) = (point_from(route, source, 0), point_from(route, source, 1));
    (next.0 - end.0).abs() + (next.1 - end.1).abs()
}

/// The coordinate along a side: x on the top and the bottom, y on the left and the right.
fn along(side: Side, point: (i32, i32)) -> i32 {
    if side_axis(side) == Axis::Down { point.0 } else { point.1 }
}

/// The coordinate across a side.
fn across(side: Side, point: (i32, i32)) -> i32 {
    if side_axis(side) == Axis::Down { point.1 } else { point.0 }
}

fn set_across(side: Side, point: &mut (i32, i32), value: i32) {
    if side_axis(side) == Axis::Down {
        point.1 = value;
    } else {
        point.0 = value;
    }
}

fn set_along(side: Side, point: &mut (i32, i32), value: i32) {
    if side_axis(side) == Axis::Down {
        point.0 = value;
    } else {
        point.1 = value;
    }
}

/// The way the line of an end goes across its side after it runs along it: −1 back toward the side's plane, 1 on away
/// from it; 0 when it does not turn again.
fn next_turn(side: Side, route: &Route, source: bool) -> i32 {
    if route.points.len() < 4 { 0 } else { (across(side, point_from(route, source, 3)) - across(side, point_from(route, source, 2))).signum() * outward(side) }
}

/// The way the line of an end goes along its side after the piece at the side: −1 or 1; 0 when it does not turn.
fn turn_of(side: Side, route: &Route, source: bool) -> i32 {
    if route.points.len() < 3 { 0 } else { (along(side, point_from(route, source, 2)) - along(side, point_from(route, source, 1))).signum() }
}

/// The route of a relation whose end the plan places: a routed one.
fn routed<'r>(router: &'r Router, edge: usize) -> &'r Route {
    router.routes[edge].as_ref().expect("an end of a routed relation")
}

/// The trunk group of the line of a routed relation.
fn trunk(router: &Router, edge: usize) -> u32 {
    router.graph().trunk_of(routed(router, edge).group)
}

/// The port of an end.
fn end_port(router: &Router, end: End) -> usize {
    let route = routed(router, end.edge);
    if end.source { route.source_port } else { route.target_port }
}

/// The node side an end stands on and its place along it.
fn end_side(router: &Router, route: &Route, source: bool) -> (NodeSide, i32) {
    let port = &router.slots.ports[if source { route.source_port } else { route.target_port }];
    ((port.node, port.side), along(port.side, (port.x, port.y)))
}

/// The same of an end on its route as it lies now.
fn side_of(router: &Router, end: End) -> (NodeSide, i32) {
    end_side(router, routed(router, end.edge), end.source)
}

/// The ends of every route by the node side they stand on, each with its place along it.
fn ends_by_side(router: &Router) -> BTreeMap<NodeSide, Vec<(End, i32)>> {
    let mut sides: BTreeMap<NodeSide, Vec<(End, i32)>> = BTreeMap::new();
    for route in router.routes.iter().flatten() {
        for source in [true, false] {
            let (side, place) = end_side(router, route, source);
            sides.entry(side).or_default().push((End { edge: route.edge, source }, place));
        }
    }
    sides
}

/// The start and the end of a side of a node's box along it, rails.
fn side_span(router: &Router, (node, side): NodeSide) -> (i32, i32) {
    let node_box = &router.slots.node_boxes[node];
    if side_axis(side) == Axis::Down {
        (node_box.x0 as i32, node_box.x1 as i32)
    } else {
        (node_box.y0 as i32, node_box.y1 as i32)
    }
}

/// The first and the last level along a side of a node's box an end may take: a rail within its corners.
fn within_corners(router: &Router, side: NodeSide) -> (i32, i32) {
    let (low, high) = side_span(router, side);
    (low + CORNER_RAILS, high - CORNER_RAILS)
}

/// The levels along `side` the side rule may lay an end of `edge` at: within the corners, and with
/// `routing.side_rule_band_reach` a band's reach within them too, as the plan's places keep it (`Bundle::within`).
fn side_rule_span(router: &Router, side: NodeSide, edge: usize) -> (i32, i32) {
    let (low, high) = within_corners(router, side);
    let reach = if router.parameters().side_rule_band_reach { router.band(edge).map_or(0, |band| band.reach) } else { 0 };
    (low + reach, high - reach)
}

/// Whether the obvious route `points` from side `sides[0]` of `nodes[0]` to side `sides[1]` of `nodes[1]` lays both
/// ends of `edge` where the side rule may (`side_rule_span`), on the sides of its strict fan if it has one.
fn obvious_fits(router: &Router, edge: usize, nodes: [usize; 2], points: &[(i32, i32)], sides: [Side; 2]) -> bool {
    if router.strict_sides.get(edge).copied().flatten().is_some_and(|strict| strict != sides) {
        return false;
    }
    [points[0], points[points.len() - 1]].into_iter().zip(nodes.into_iter().zip(sides)).all(|(point, side)| {
        let (low, high) = side_rule_span(router, side, edge);
        (low..=high).contains(&along(side.1, point))
    })
}

impl Bundle {
    /// From the place to the middle of the bundle's reach, rails: the middle stands where the plan spreads.
    fn offset(&self) -> i32 {
        (self.after - self.before).div_euclid(2)
    }

    /// Whether the bundle at `place` stands within the corners of a side.
    fn within(&self, place: i32, span: (i32, i32)) -> bool {
        place - self.before >= span.0 + CORNER_RAILS && place + self.after <= span.1 - CORNER_RAILS
    }

    /// The rails between the place of this bundle and that of the `next` one along the side at least: a rail between
    /// their lanes; a rail past a band's reach, which keeps the other's end off the band's zone as the router keeps a
    /// piece off it (`Router::band_room`) — the zones of two bands may share the rail between them —; and room for
    /// their ends — heads and bands — and the gap, so no two ends touch.
    fn need(&self, next: &Bundle) -> i32 {
        let heads = (self.heads.1 + next.heads.0 - HEAD_TOLERANCE).ceil() as i32;
        let lanes = self.lanes.1 + next.lanes.0 + 1;
        let zone = self.band.max(next.band) + 1;
        lanes.max(zone).max(heads)
    }
}

/// Ends this much nearer than their reach still stand apart, rails: the rounding of the picture.
const HEAD_TOLERANCE: f64 = 1e-6;

/// The rank of a bundle along its side by where its lines go.
fn rank(bundle: &Bundle) -> i32 {
    match bundle.turn {
        -1 => -WAYS_APART + bundle.out,
        0 => 0,
        _ => WAYS_APART - bundle.out,
    }
}

/// The order of the bundles along a side: by `rank`, and of two that share the rank the one whose line turns back
/// toward the side outermost (`Bundle::next`).
fn order(bundle: &Bundle) -> (i32, i8) {
    (rank(bundle), bundle.next * -bundle.turn)
}

/// How far a lane of the far port moves the ends of a bundle along its side, rails (`Router::far_lane_shift`): the
/// least of its ends' shifts, 0 when one of them stands at its port.
fn carried(router: &Router, side: Side, bundle: &Bundle) -> f64 {
    let shifts: Vec<f64> = bundle.ends.iter().map(|end| router.far_lane_shift(end.edge, end.source, side)).collect();
    if shifts.iter().all(|&shift| shift > 0.0) {
        shifts.iter().copied().fold(f64::INFINITY, f64::min)
    } else if shifts.iter().all(|&shift| shift < 0.0) {
        shifts.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    } else {
        0.0
    }
}

/// Whether the lines of two bundles of a side cross by the order they stand in: the piece after the first turn of one
/// crosses the piece at the side of the other (`turns_across`).
fn cross_by_order(router: &Router, side: Side, first: &Bundle, second: &Bundle) -> bool {
    first.ends.iter().any(|&a| second.ends.iter().any(|&b| turns_across(router, side, a, b) || turns_across(router, side, b, a)))
}

/// The bundles of a side in their order (rule 2): the routing's order, which leads every line past the nodes about it;
/// only two whose lines cross by it, or two at one place, which the routing gave no order, stand by where their lines go
/// (`order`), so no two lines leaving the side cross by their order. Of the bundles free to come next, the one the routing placed first comes first.
fn in_order(router: &Router, side: Side, mut bundles: Vec<Bundle>) -> Vec<Bundle> {
    bundles.sort_by(|first, second| (first.place, &first.ends).cmp(&(second.place, &second.ends)));
    let count = bundles.len();
    // before[j]: the bundles that must stand before the bundle j.
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); count];
    for first in 0..count {
        for second in first + 1..count {
            // Two bundles at one place — lanes of one port — have no order of the routing's.
            if bundles[first].place != bundles[second].place && !cross_by_order(router, side, &bundles[first], &bundles[second]) {
                continue;
            }
            match order(&bundles[first]).cmp(&order(&bundles[second])) {
                std::cmp::Ordering::Less => before[second].push(first),
                std::cmp::Ordering::Greater => before[first].push(second),
                std::cmp::Ordering::Equal => {}
            }
        }
    }
    let mut taken = vec![false; count];
    let mut sequence = Vec::with_capacity(count);
    while sequence.len() < count {
        let next = (0..count).find(|&index| !taken[index] && before[index].iter().all(|&other| taken[other])).expect("the rank orders the crossing pairs");
        taken[next] = true;
        sequence.push(next);
    }
    let mut slots: Vec<Option<Bundle>> = bundles.into_iter().map(Some).collect();
    sequence.into_iter().map(|index| slots[index].take().expect("each bundle once")).collect()
}

/// The even place of the bundle `index` of `count` on a side from `low` to `high`: at `(index + 1) / (count + 1)` of
/// it — or, with a `step` wider than that, the step apart symmetric about the middle —, rounded to a rail away from
/// the middle; with the other rail where the place falls halfway between two rails.
fn even_place(low: i32, high: i32, index: usize, count: usize, step: i32) -> (i32, Option<i32>) {
    let middle = (low + high) as f64 / 2.0;
    let even = (high - low) as f64 / (count + 1) as f64;
    let exact = if f64::from(step) > even {
        middle + (index as f64 - (count as f64 - 1.0) / 2.0) * f64::from(step)
    } else {
        low as f64 + (index + 1) as f64 * even
    };
    if (exact - exact.floor() - 0.5).abs() < HALF_RAIL_TOLERANCE {
        let (floor, ceil) = (exact.floor() as i32, exact.ceil() as i32);
        if exact < middle { (floor, Some(ceil)) } else { (ceil, Some(floor)) }
    } else {
        (exact.round() as i32, None)
    }
}

/// Whether the bundle `index` at `target` keeps clear of its neighbours at `places` and stands within the corners.
fn stands(bundles: &[Bundle], places: &[i32], index: usize, target: i32, span: (i32, i32)) -> bool {
    let bundle = &bundles[index];
    let clear_before = index == 0 || target - places[index - 1] >= bundles[index - 1].need(bundle);
    let clear_after = index + 1 == bundles.len() || places[index + 1] - target >= bundle.need(&bundles[index + 1]);
    clear_before && clear_after && bundle.within(target, span)
}

/// Whether a port of the side of an end stands at `place`, or may open there: no node, frame's title or corner in its
/// straight piece.
fn port_fits(router: &Router, end: End, place: i32) -> bool {
    let port = &router.slots.ports[end_port(router, end)];
    let start = side_span(router, (port.node, port.side)).0;
    router.slots.port_fits(port.node, port.side, place - start, router.parameters().port_straight)
}

/// A bundle not held whose place has no port for one of its ends, or for a far end `far` gives — the far ends of its
/// straight lines —, takes the nearest place where all fit, the side of the routing's place first, where it keeps
/// clear of its neighbours within the corners; with none, it keeps its place.
fn fit_ports(router: &Router, bundles: &[Bundle], places: &mut [i32], span: (i32, i32)) {
    for index in 0..bundles.len() {
        let bundle = &bundles[index];
        let fits = |place: i32| bundle.ends.iter().all(|&end| port_fits(router, end, place));
        if bundle.held.is_some() || fits(places[index]) {
            continue;
        }
        let toward = if bundle.place < places[index] { -1 } else { 1 };
        let at = places[index];
        let nearest = (1..=span.1 - span.0).flat_map(|step| [at + toward * step, at - toward * step]).find(|&place| stands(bundles, places, index, place, span) && fits(place));
        if let Some(place) = nearest {
            places[index] = place;
        }
    }
}

/// The places of the bundles of a side, in their order: the middle of each even along it; the bundles held keep their
/// places, and the others stand evenly in the room left them — between the middles of two held ones, or between a
/// held one and the end of the side — as the bundles of a side stand along it. A fixed bundle (`Bundle::fixed`) bounds
/// no room: the others stand at the places they take with it at its own, so where it stands moves none of them; where
/// they would not keep clear of it so, it bounds their room as a held one. Neighbours that would stand nearer than
/// their ends need (`Bundle::need`) stand that far apart, symmetric about the middle of their room, when `widen`
/// (`routing.head_room`). None when they do not fit between the corners so. With each place the other rail of a
/// halfway place (`even_place`).
fn places(bundles: &[Bundle], span: (i32, i32), widen: bool) -> Option<(Vec<i32>, Vec<Option<i32>>)> {
    let fixed = bundles.iter().any(|bundle| bundle.fixed);
    spread(bundles, span, widen, false).or_else(|| if fixed { spread(bundles, span, widen, true) } else { None })
}

/// The places of `places`, the fixed bundles bounding rooms when `bounding`; None where the reach of a bundle leaves the
/// corners: a side too short for its bundles on whole rails keeps the routing's places, and the picture spreads it in
/// pixels.
fn spread(bundles: &[Bundle], span: (i32, i32), widen: bool, bounding: bool) -> Option<(Vec<i32>, Vec<Option<i32>>)> {
    let count = bundles.len();
    let bounds = |at: usize| bundles[at].held.is_some() && (bounding || !bundles[at].fixed);
    let middle = |at: usize| bundles[at].held.map(|place| place + bundles[at].offset());
    let mut places: Vec<i32> = bundles.iter().map(|bundle| bundle.held.unwrap_or_default()).collect();
    let mut others: Vec<Option<i32>> = vec![None; count];
    // Each run of bundles between two held ones or the ends of the side.
    let mut first = 0;
    while first < count {
        if bounds(first) {
            first += 1;
            continue;
        }
        let last = (first..count).find(|&index| bounds(index)).unwrap_or(count);
        let low = if first == 0 { span.0 } else { middle(first - 1)? };
        let high = if last == count { span.1 } else { middle(last)? };
        let run = last - first;
        let step = if widen { (first + 1..last).map(|index| bundles[index - 1].need(&bundles[index])).max().unwrap_or(0) } else { 0 };
        for index in (first..last).filter(|&index| bundles[index].held.is_none()) {
            let (even, other) = even_place(low, high, index - first, run, step);
            places[index] = even - bundles[index].offset();
            others[index] = other.map(|other| other - bundles[index].offset());
        }
        first = last;
    }
    let fits = bundles.iter().zip(&places).all(|(bundle, &place)| bundle.within(place, span));
    let apart = (1..count).all(|index| places[index] - places[index - 1] >= bundles[index - 1].need(&bundles[index]));
    (fits && apart).then_some((places, others))
}

/// The bundles at one side of a node, from the routes as the routing laid them, with where their lines go and their
/// reach; `held` — the places set before. The ends at one port are one bundle where they run on together: the ends of
/// one group — a fan's trunk, merged lines — and lanes of other groups that run on together past the straight piece of
/// the port. A line of another group that turns off right at that piece shares no more than the port: it is a bundle
/// of its own and takes a port of its own. A bundle held only at the places of `fixed` is fixed (`Bundle::fixed`).
/// `groups` — the ends of the side by bundle (`groups_of`).
fn bundles_of(router: &Router, side: Side, groups: Vec<(i32, Vec<End>)>, held: &BTreeMap<End, i32>, fixed: &BTreeMap<End, i32>) -> Vec<Bundle> {
    groups
        .into_iter()
        .map(|(place, ends)| {
            let out = ends.iter().map(|end| end_piece(routed(router, end.edge), end.source)).min().unwrap_or(i32::MAX);
            // The way every end of the bundle takes, 0 when they differ.
            let one = |way: &dyn Fn(&Route, bool) -> i32| {
                let mut ways = ends.iter().map(|end| way(routed(router, end.edge), end.source) as i8);
                let first = ways.next().unwrap_or(0);
                if ways.all(|other| other == first) { first } else { 0 }
            };
            // The way most of its lines turn: a block whose lines turn both ways stands where the most of them go, 0 on a tie.
            let turn = ends.iter().map(|end| turn_of(side, routed(router, end.edge), end.source)).sum::<i32>().signum() as i8;
            let next = one(&|route, source| next_turn(side, route, source));
            let band = ends.iter().map(|end| router.band(end.edge).map_or(0, |band| band.reach)).max().unwrap_or(0);
            let port = end_port(router, ends[0]);
            let lane_ends: Vec<(usize, bool)> = ends.iter().map(|end| (end.edge, end.source)).collect();
            let (before, after) = router.lane_reach(port, &lane_ends).unwrap_or((0, 0));
            let heads = if router.parameters().head_room { router.end_extent(port, lane_ends.iter().copied()) } else { (0.0, 0.0) };
            let held_at = |end: &End| held.get(end).copied();
            let fixed = ends.iter().any(|end| held_at(end).is_some()) && ends.iter().all(|end| held_at(end).is_none() || held_at(end) == fixed.get(end).copied());
            let held = ends.iter().find_map(held_at);
            Bundle { place, ends, turn, out, next, before: before.max(band), after: after.max(band), lanes: (before, after), band, heads, held, fixed }
        })
        .collect()
}

/// The ends of a side by bundle, each with its place: the ends at one port whose lines run on together; an end in
/// `parted` joins no line of another trunk group.
fn groups_of(router: &Router, ends: &[(End, i32)], parted: &Parted) -> Vec<(i32, Vec<End>)> {
    let joins = |end: End, other: End| {
        run_on_together(router, end, other) && (trunk(router, end.edge) == trunk(router, other.edge) || !(parted.contains_key(&end) || parted.contains_key(&other)))
    };
    let mut by_place: BTreeMap<i32, Vec<Vec<End>>> = BTreeMap::new();
    for &(end, place) in ends {
        let bundles = by_place.entry(place).or_default();
        let joined: Vec<usize> = (0..bundles.len()).filter(|&index| bundles[index].iter().any(|&other| joins(end, other))).collect();
        let mut bundle = vec![end];
        for &index in joined.iter().rev() {
            bundle.extend(bundles.remove(index));
        }
        bundle.sort();
        bundles.push(bundle);
    }
    by_place.into_iter().flat_map(|(place, bundles)| bundles.into_iter().map(move |ends| (place, ends))).collect()
}

/// Whether the lines of two ends at one port run on together: lines of one trunk group — a fan's branches, whatever
/// their looks —, or lanes of two trunks that go on along one piece past the straight piece of the port.
fn run_on_together(router: &Router, first: End, second: End) -> bool {
    let piece = |end: End| end_piece(routed(router, end.edge), end.source);
    one_block(router, first, second) || trunk(router, first.edge) == trunk(router, second.edge) || piece(first).min(piece(second)) > router.parameters().port_straight
}

/// Whether two ends at one port make one block (rule 1): lines of one trunk group drawn alike — a fan's branches, lines
/// of a look the graph merges —, or lines drawn as every relation, no look of their own, that leave the port together
/// or enter it together: a bundle of one look. Ends of two drawn looks of one trunk group whose lines part at the
/// port's straight piece are two blocks: they never stand at one point of a side (`LineKey::drawn_alike`). Lines of a
/// look of their own bundle by their trunk groups alone, wherever the look is written — on the relations or in a type —
/// so one look draws one picture.
fn one_block(router: &Router, first: End, second: End) -> bool {
    let keys = &router.graph().line_keys;
    let key = |edge: usize| keys.get(edge).unwrap_or(&None);
    let plain = |end: End| key(end.edge).is_none();
    (trunk(router, first.edge) == trunk(router, second.edge) && crate::looks::LineKey::drawn_alike(key(first.edge), key(second.edge)))
        || (first.source == second.source && plain(first) && plain(second))
}

/// The ends whose lines run on along one track with the line of a relation of another trunk group out of one port —
/// compatible looks, one way —, each with that relation.
fn one_tracks(router: &Router) -> Parted {
    let mut by_port: BTreeMap<usize, Vec<End>> = BTreeMap::new();
    for route in router.routes.iter().flatten() {
        by_port.entry(route.source_port).or_default().push(End { edge: route.edge, source: true });
        by_port.entry(route.target_port).or_default().push(End { edge: route.edge, source: false });
    }
    let key = |edge: usize| router.graph().line_keys.get(edge).unwrap_or(&None);
    let mut shared = Parted::new();
    for ends in by_port.values().filter(|ends| ends.len() > 1) {
        for &end in ends {
            let other = ends.iter().find(|&&other| {
                other.edge != end.edge
                    && other.source == end.source
                    && trunk(router, other.edge) != trunk(router, end.edge)
                    && crate::looks::LineKey::compatible(key(end.edge), key(other.edge), end.source)
                    && run_on_together(router, end, other)
            });
            if let Some(&other) = other {
                shared.insert(end, other.edge);
            }
        }
    }
    shared
}

/// The ends of `one_tracks` of labelled relations with no piece of their line's own that holds the label
/// (`RouterParameters::label_room`): beside the piece they share, the label would be read as the other relation's. The
/// ends in `held` stay out; none when not `part` (`routing.part_shared_tracks`).
fn shared_tracks(router: &Router, held: &BTreeMap<End, i32>, part: bool) -> Parted {
    if !part {
        return Parted::new();
    }
    // Two lines of one trunk group drawn alike — a fan's trunk — or of one implicit bundle are never parted: the
    // parting tears no fan and no bundle, as the plan does not (C9).
    let whole = |end: End, other: usize| {
        let keys = &router.graph().line_keys;
        let key = |edge: usize| keys.get(edge).unwrap_or(&None);
        crate::hubs::bundled(router.graph(), &router.slots, end.edge, other)
            || (trunk(router, end.edge) == trunk(router, other) && crate::looks::LineKey::drawn_alike(key(end.edge), key(other)))
    };
    one_tracks(router).into_iter().filter(|&(end, other)| !held.contains_key(&end) && !holds_label(router, end.edge) && !whole(end, other)).collect()
}

/// Whether the routed line of `edge` holds its label on a piece of its own: a straight run no line of another
/// relation shares, as long as the label needs (`RouterParameters::label_room`); a fan's shared label on its lines
/// (`fan_holds_label`). True for a relation without a label.
fn holds_label(router: &Router, edge: usize) -> bool {
    let Some(room) = router.parameters().label_room[edge] else { return true };
    match router.parameters().label_fan[edge] {
        Some(fan) => fan_holds_label(router, fan, room),
        None => crate::labels::route_runs(router, routed(router, edge)).iter().any(|run| !run.shared && run.length() >= room[usize::from(!run.horizontal)]),
    }
}


/// Whether the lines of a fan hold its shared label on a piece of their own: a straight stretch `room` long — along a
/// horizontal piece and along a vertical one — where no line of another relation runs, off the leaf at the fan's far
/// ends, where the label of the whole fan does not go.
fn fan_holds_label(router: &Router, fan: usize, room: [f64; 2]) -> bool {
    let graph = router.graph();
    let outgoing = graph.fans[fan].direction == crate::graph::FanDirection::Outgoing;
    let routes: Vec<&Route> = graph.fans[fan].edges.iter().filter_map(|&edge| router.routes[edge].as_ref()).collect();
    let segment = |a: usize, b: usize| (a.min(b), a.abs_diff(b) == 1);
    let mut fan_count: BTreeMap<(usize, bool), u16> = BTreeMap::new();
    for route in &routes {
        for pair in route.crossings.windows(2) {
            *fan_count.entry(segment(pair[0], pair[1])).or_default() += 1;
        }
    }
    let own = |key: (usize, bool)| router.segment_route_count(key.0, key.1) == fan_count[&key];
    routes.iter().any(|route| {
        // The straight runs of the route, each a list of its segments.
        let mut runs: Vec<Vec<(usize, bool)>> = Vec::new();
        for pair in route.crossings.windows(2) {
            let key = segment(pair[0], pair[1]);
            match runs.last_mut() {
                Some(run) if run.last().is_some_and(|last| last.1 == key.1) => run.push(key),
                _ => runs.push(vec![key]),
            }
        }
        let leaf = if outgoing { runs.len() - 1 } else { 0 };
        runs.iter().enumerate().filter(|&(index, _)| runs.len() == 1 || index != leaf).any(|(_, run)| {
            let need = room[usize::from(!run[0].1)];
            run.split(|&key| !own(key)).any(|stretch| stretch.len() as f64 >= need)
        })
    })
}

/// The ends tied to `end` on the facing side of another node — they stand best level with it —, each with its node
/// side and whether it is the far end of a straight line: the far end of a straight line or of a line with one jog,
/// and the ends of the lines that join the trunk of its line from that side — lines of its group or lanes into the
/// same port, whose pieces at their ports end on one line across them and go on along it the same way.
fn tied_ends(router: &Router, end: End, side: NodeSide) -> Vec<(End, NodeSide, bool)> {
    let mut tied = Vec::new();
    let Some(route) = router.routes[end.edge].as_ref() else { return tied };
    let facing = |other: NodeSide| other.0 != side.0 && other.1 == OPPOSITE_SIDE[side.1];
    let far = End { edge: end.edge, source: !end.source };
    let (far_side, _) = end_side(router, route, far.source);
    if facing(far_side) && (route.points.len() == 2 || route.points.len() == 4) {
        tied.push((far, far_side, route.points.len() == 2));
    }
    if route.points.len() < 3 {
        return tied;
    }
    // Where the piece at the side ends across it, and the way the line goes on.
    let onward = |route: &Route, source: bool| (across(side.1, point_from(route, source, 1)), turn_of(side.1, route, source));
    let far_port = |route: &Route, source: bool| if source { route.target_port } else { route.source_port };
    for other in router.routes.iter().flatten().filter(|other| other.edge != end.edge) {
        for source in [true, false] {
            let (other_side, _) = end_side(router, other, source);
            if !facing(other_side) || (other.group != route.group && far_port(other, source) != far_port(route, end.source)) {
                continue;
            }
            if other.points.len() >= 3 && onward(other, source) == onward(route, end.source) {
                tied.push((End { edge: other.edge, source }, other_side, false));
            }
        }
    }
    tied
}

/// The band chains through the nodes, as the routes lie: an end of a band entering a node linked to the end of a band of
/// its look (`DiagramGraph::chain_partners`) leaving the opposite side of that node — the chain runs on through the node
/// there. Each end has one link at most: the pairs of two straight bands first — the chain reads as one axis —, then
/// the pairs nearest in level. By end, both ways.
type Links = BTreeMap<End, End>;

fn chain_links(router: &Router) -> Links {
    let graph = router.graph();
    let mut links = Links::new();
    if graph.band_chains.is_empty() {
        return links;
    }
    let mut pairs: Vec<(bool, i32, End, End)> = Vec::new();
    for route in router.routes.iter().flatten() {
        let ((node, side), place) = end_side(router, route, false);
        for &exit in graph.chain_partners(route.edge, true) {
            let Some(onward) = router.routes[exit].as_ref() else { continue };
            let ((exit_node, exit_side), exit_place) = end_side(router, onward, true);
            if exit_node == node && exit_side == OPPOSITE_SIDE[side] {
                // A straight band through the node runs on in a straight band first: the chain reads as one axis.
                let bent = route.points.len() > 2 || onward.points.len() > 2;
                pairs.push((bent, (place - exit_place).abs(), End { edge: route.edge, source: false }, End { edge: exit, source: true }));
            }
        }
    }
    pairs.sort();
    for (_, _, entry, exit) in pairs {
        if !links.contains_key(&entry) && !links.contains_key(&exit) {
            links.insert(entry, exit);
            links.insert(exit, entry);
        }
    }
    links
}

/// Whether the straight line of `edge` between the facing sides `side` and `far_side` has no level for both its ends
/// where the side rule may lay them (`side_rule_span`) — a band too wide for the overlap of a short side and a long one.
/// Its ends then make no level group: each takes the place of its own side, and the line jogs halfway between them
/// (rule 4, `moved_route`).
fn no_shared_level(router: &Router, edge: usize, side: NodeSide, far_side: NodeSide) -> bool {
    let (here, there) = (side_rule_span(router, side, edge), side_rule_span(router, far_side, edge));
    here.0.max(there.0) > here.1.min(there.1)
}

/// The ends an end on `side` stands level with in a level group (rule 4), each with whether a band chain's link ties
/// them: the far ends of its straight line and — unless `hard` — of its line with one jog, and the joins of its trunk;
/// and the end its chain's link runs on to.
fn group_ties(router: &Router, end: End, side: NodeSide, links: &Links, hard: bool) -> Vec<(End, bool)> {
    tied_ends(router, end, side)
        .into_iter()
        .filter(|&(_, far_side, straight)| if straight { !no_shared_level(router, end.edge, side, far_side) } else { !hard })
        .map(|(other, _, _)| (other, false))
        .chain(links.get(&end).map(|&other| (other, true)))
        .collect()
}

/// The bundles of one side in their order at their even places (rules 1–3), the ends of `held` held, a place where no
/// port fits moved to the nearest that fits; None when they do not fit between its corners.
fn place_side(router: &Router, side: NodeSide, ends: &[(End, i32)], held: &BTreeMap<End, i32>, fixed: &BTreeMap<End, i32>, parted: &Parted) -> Option<(Vec<Bundle>, Vec<i32>)> {
    let bundles = in_order(router, side.1, bundles_of(router, side.1, groups_of(router, ends, parted), held, fixed));
    let span = side_span(router, side);
    let (mut places, _) = places(&bundles, span, router.parameters().head_room)?;
    // A bundle a lane of its far port carries stands off its port by that lane (`Router::far_lane_shift`): it is placed
    // so that it is drawn at its even place.
    for (bundle, place) in bundles.iter().zip(places.iter_mut()) {
        if bundle.held.is_none() {
            *place -= carried(router, side.1, bundle).round() as i32;
        }
    }
    fit_ports(router, &bundles, &mut places, span);
    Some((bundles, places))
}

/// A bundle of a side: the side and its index among the side's bundles in their order.
type Placed = (NodeSide, usize);

/// A member of a level group: a bundle the plan places, or an end of a side that keeps the routing's places.
type Member = Result<Placed, End>;

/// The level groups (rule 4): the bundles whose ends stand best level with each other — the two ends of a straight line
/// or of a line with one jog between facing sides, the branches that join one trunk from facing sides (`tied_ends`),
/// the two ends of a band chain's link through its node (`chain_links`) —, joined as far as they reach; each with
/// whether a chain's link joins it. In the order of their first members.
fn level_groups(router: &Router, placed: &BTreeMap<NodeSide, (Vec<Bundle>, Vec<i32>)>, links: &Links, hard: bool) -> Vec<(Vec<Member>, bool)> {
    let mut at: BTreeMap<End, Member> = BTreeMap::new();
    for (&side, (bundles, _)) in placed {
        for (index, bundle) in bundles.iter().enumerate() {
            at.extend(bundle.ends.iter().map(|&end| (end, Ok((side, index)))));
        }
    }
    let mut parent: BTreeMap<Member, Member> = BTreeMap::new();
    let root = |parent: &BTreeMap<Member, Member>, mut item: Member| {
        while let Some(&up) = parent.get(&item).filter(|&&up| up != item) {
            item = up;
        }
        item
    };
    let mut chained: BTreeSet<Member> = BTreeSet::new();
    for (&end, &own) in &at {
        let Ok((side, _)) = own else { continue };
        for (other, link) in group_ties(router, end, side, links, hard) {
            let (first, second) = (root(&parent, own), root(&parent, at.get(&other).copied().unwrap_or(Err(other))));
            let low = first.min(second);
            parent.insert(first.max(second), low);
            parent.entry(low).or_insert(low);
            if link {
                chained.insert(low);
            }
        }
    }
    let mut groups: BTreeMap<Member, (Vec<Member>, bool)> = BTreeMap::new();
    for &item in parent.keys() {
        groups.entry(root(&parent, item)).or_default().0.push(item);
    }
    for &item in &chained {
        groups.entry(root(&parent, item)).or_default().1 = true;
    }
    groups.into_values().filter(|(members, _)| members.len() > 1).collect()
}

/// The place of a member of a level group: its bundle's place, or where a kept end stands.
fn member_place(router: &Router, placed: &BTreeMap<NodeSide, (Vec<Bundle>, Vec<i32>)>, member: &Member) -> i32 {
    match *member {
        Ok((side, index)) => placed[&side].1[index],
        Err(end) => side_of(router, end).1,
    }
}

/// The levels a level group may take. A member whose place lies beyond the levels its sides share cannot stand even with its line straight, and bounds no level: its line serves the other
/// sides. Each other member allows the levels within half its side's spacing about its place — the side's length over
/// its bundles and one —, a member of a band chain any within the corners, a held or kept one its place alone.
fn group_window(router: &Router, placed: &BTreeMap<NodeSide, (Vec<Bundle>, Vec<i32>)>, group: &[Member], chained: bool) -> (i32, i32) {
    let common = group.iter().fold((i32::MIN, i32::MAX), |(low, high), member| {
        let (start, end) = within_corners(router, match *member {
            Ok((side, _)) => side,
            Err(end) => side_of(router, end).0,
        });
        (low.max(start), high.min(end))
    });
    group.iter().fold((i32::MIN, i32::MAX), |(low, high), member| {
        let at = member_place(router, placed, member);
        let (from, to) = match *member {
            Ok((side, index)) if placed[&side].0[index].held.is_none() => {
                let bundles = &placed[&side].0;
                let (start, end) = within_corners(router, side);
                let span = side_span(router, side);
                let half = f64::from(span.1 - span.0) / (bundles.len() + 1) as f64 / 2.0;
                if chained || !(common.0..=common.1).contains(&at) {
                    (start + bundles[index].before, end - bundles[index].after)
                } else {
                    ((f64::from(at) - half - HALF_RAIL_TOLERANCE).ceil() as i32, (f64::from(at) + half + HALF_RAIL_TOLERANCE).floor() as i32)
                }
            }
            _ => (at, at),
        };
        (low.max(from), high.min(to))
    })
}

/// The dispatcher (rules 1–4): every side alone, its bundles at their even places; then each level group at one
/// level, the level nearest the mean of their places where every bundle of it keeps clear of its neighbours within the
/// corners and has its ports. A group a band chain's link joins (the chain outranks the even spread) takes any
/// such level where the other bundles of its sides still stand evenly about it, and they do; any other group only a
/// level within half its side's spacing of every bundle's place — else its bundles keep their even places, and a straight
/// line among them bends there and back (`moved_route`). The new places of the ends the plan moves, by end, and the
/// sides it places.
fn plan(router: &Router, left_out: &BTreeSet<NodeSide>, pinned: &BTreeMap<End, i32>, fixed: bool, parted: &Parted) -> (BTreeMap<End, i32>, BTreeSet<NodeSide>) {
    let none = BTreeMap::new();
    let fixed = if fixed { pinned } else { &none };
    let sides = ends_by_side(router);
    let links = chain_links(router);
    let mut held = pinned.clone();
    let mut placed: BTreeMap<NodeSide, (Vec<Bundle>, Vec<i32>)> = sides
        .iter()
        .filter(|(side, _)| !left_out.contains(side))
        .filter_map(|(&side, ends)| Some((side, place_side(router, side, ends, &held, fixed, parted)?)))
        .collect();
    // A group whose sides share no level keeps the ends its straight lines and band chains tie; the ends a line with one
    // jog or a join of a trunk ties to them give way, and their lines keep their jogs.
    let hard = level_groups(router, &placed, &links, true);
    let mut groups: Vec<(Vec<Member>, bool)> = Vec::new();
    for (group, chained) in level_groups(router, &placed, &links, false) {
        let window = group_window(router, &placed, &group, chained);
        if window.0 <= window.1 {
            groups.push((group, chained));
        } else {
            groups.extend(hard.iter().filter(|(part, _)| part.iter().all(|member| group.contains(member))).cloned());
        }
    }
    groups.sort_by_key(|(_, chained)| !chained);
    for (group, chained) in groups {
        let place = |placed: &BTreeMap<NodeSide, (Vec<Bundle>, Vec<i32>)>, member: &Member| member_place(router, placed, member);
        let window = group_window(router, &placed, &group, chained);
        let mean = group.iter().map(|member| f64::from(place(&placed, member))).sum::<f64>() / group.len() as f64;
        // The level fewest rails from the places of the group in all, then the one most of them stand at already — most
        // bundles stay at their even places —, then the one nearest their mean.
        let off = |level: i32| group.iter().map(|member| (level - place(&placed, member)).abs()).sum::<i32>();
        let away = |level: i32| group.iter().filter(|member| place(&placed, member) != level).count();
        let mut levels: Vec<i32> = (window.0..=window.1).collect();
        levels.sort_by(|a, b| {
            (off(*a), away(*a)).cmp(&(off(*b), away(*b))).then((f64::from(*a) - mean).abs().total_cmp(&(f64::from(*b) - mean).abs())).then(a.cmp(b))
        });
        let members: Vec<Placed> = group.iter().filter_map(|member| member.ok()).collect();
        let fits = |level: i32| members.iter().all(|&(side, index)| placed[&side].0[index].ends.iter().all(|&end| port_fits(router, end, level)));
        for level in levels.into_iter().filter(|&level| fits(level)) {
            if chained {
                // The sides of the chain placed again about its ends held at the level.
                let mut trial = held.clone();
                trial.extend(members.iter().flat_map(|&(side, index)| placed[&side].0[index].ends.iter().map(move |&end| (end, level))));
                let again: Option<Vec<(NodeSide, (Vec<Bundle>, Vec<i32>))>> =
                    members.iter().map(|&(side, _)| side).collect::<BTreeSet<_>>().into_iter().map(|side| Some((side, place_side(router, side, &sides[&side], &trial, fixed, parted)?))).collect();
                if let Some(again) = again {
                    held = trial;
                    placed.extend(again);
                    break;
                }
            } else if members.iter().all(|&(side, index)| stands(&placed[&side].0, &placed[&side].1, index, level, side_span(router, side))) {
                for &(side, index) in &members {
                    placed.get_mut(&side).expect("a placed side").1[index] = level;
                }
                break;
            }
        }
    }
    let moved = placed
        .values()
        .flat_map(|(bundles, places)| bundles.iter().zip(places).flat_map(|(bundle, &place)| bundle.ends.iter().map(move |&end| (end, place))))
        .filter(|&(end, place)| side_of(router, end).1 != place)
        .collect();
    (moved, placed.into_keys().collect())
}

/// The ports of a route's ends at their new places, opened for the plan where none stands; None where no port fits.
fn moved_ports(router: &mut Router, route: &Route, moved: &BTreeMap<End, i32>) -> Option<[usize; 2]> {
    let mut ports = [route.source_port, route.target_port];
    for source in [true, false] {
        let Some(&place) = moved.get(&End { edge: route.edge, source }) else { continue };
        let port = &router.slots.ports[ports[usize::from(!source)]];
        let (node, side, extra) = (port.node, port.side, port.extra);
        let start = side_span(router, (node, side)).0;
        ports[usize::from(!source)] = router.port_at(node, side, place - start, extra)?;
    }
    Some(ports)
}

/// A route with its ends moved to their new places: the piece at a moved port slid along its side, the next piece
/// lengthened or shortened, points that meet or line up merged. None when a piece would turn back on another or no
/// port fits at a new place.
fn moved_route(router: &mut Router, route: &Route, moved: &BTreeMap<End, i32>) -> Option<Route> {
    let mut points = route.points.clone();
    let count = points.len();
    let ports = moved_ports(router, route, moved)?;
    // A straight line whose ends stand at two levels (rule 4) bends there and back halfway between its sides.
    let side = router.slots.ports[route.source_port].side;
    let level = |source: bool| moved.get(&End { edge: route.edge, source }).copied().unwrap_or_else(|| along(side, points[usize::from(!source)]));
    if jogs(router, route, moved) {
        let (mut start, mut end) = (points[0], points[1]);
        set_along(side, &mut start, level(true));
        set_along(side, &mut end, level(false));
        let middle = (across(side, start) + across(side, end)).div_euclid(2);
        let (mut first, mut second) = (start, end);
        set_across(side, &mut first, middle);
        set_across(side, &mut second, middle);
        return Some(router.moved_route(route, vec![start, first, second, end], ports));
    }
    for source in [true, false] {
        let Some(&place) = moved.get(&End { edge: route.edge, source }) else { continue };
        let side = router.slots.ports[if source { route.source_port } else { route.target_port }].side;
        let (at, next) = if source { (0, 1) } else { (count - 1, count - 2) };
        set_along(side, &mut points[at], place);
        set_along(side, &mut points[next], place);
    }
    let points = straightened(points)?;
    Some(router.moved_route(route, points, ports))
}

/// Whether a straight line's ends stand at two levels among the places `moved`: it bends there and back (rule 4).
fn jogs(router: &Router, route: &Route, moved: &BTreeMap<End, i32>) -> bool {
    let side = router.slots.ports[route.source_port].side;
    let level = |source: bool| moved.get(&End { edge: route.edge, source }).copied().unwrap_or_else(|| along(side, route.points[usize::from(!source)]));
    route.points.len() == 2 && level(true) != level(false)
}

/// The bends a moved route may take: its own, and two more for a straight line that jogs (`jogs`).
fn bends_allowed(router: &Router, route: &Route, moved: &BTreeMap<End, i32>) -> usize {
    route.bends + if jogs(router, route, moved) { JOG_BENDS } else { 0 }
}

/// The points of a route with points that meet or line up merged; None when a piece turns back on another or runs
/// askew.
fn straightened(mut points: Vec<(i32, i32)>) -> Option<Vec<(i32, i32)>> {
    points.dedup();
    let mut index = 1;
    while index + 1 < points.len() {
        let (a, b, c) = (points[index - 1], points[index], points[index + 1]);
        if (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) == 0 {
            // In line: the same way merges; a way back is no route.
            if (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1) < 0 {
                return None;
            }
            points.remove(index);
        } else {
            index += 1;
        }
    }
    if points.len() < 2 || points.windows(2).any(|pair| pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1) {
        return None;
    }
    Some(points)
}

/// The way a line leaves a side: +1 or −1 along the axis across it.
fn outward(side: Side) -> i32 {
    STEP_X[side] + STEP_Y[side]
}

/// The point at `along` along a side and `across` across it.
fn point_on(side: Side, along: i32, across: i32) -> (i32, i32) {
    if side_axis(side) == Axis::Down { (along, across) } else { (across, along) }
}

/// The lines with no bend or one between the boxes of two nodes, `nodes` — source, target —, each with the sides of its
/// two ends, in the order of the side rule: straight between two sides that face each other, from the middle of the
/// stretch both share outwards; then one bend, out of a side of one node and into a side of the other, each piece the
/// straight piece of its port long at least, the corner nearest the middles of the two sides first. Every level within
/// the corners of a side is a place; a piece that a node box stops is none.
fn obvious_routes(router: &Router, nodes: [usize; 2]) -> Vec<ObviousRoute> {
    let straight = router.parameters().port_straight;
    let slots = &router.slots;
    let inside = |node: usize, side: Side| within_corners(router, (nodes[node], side));
    // The coordinate of a side across it.
    let level = |node: usize, side: Side| {
        let node_box = slots.node_boxes[nodes[node]];
        (match side {
            RIGHT => node_box.x1,
            DOWN => node_box.y1,
            LEFT => node_box.x0,
            _ => node_box.y0,
        }) as i32
    };
    // How far a piece out of a side at a level runs clear of node boxes, up to `limit`: the last free rail across.
    let reach = |node: usize, side: Side, at: i32, limit: i32| {
        let mut across = level(node, side);
        while across != limit {
            let (x, y) = point_on(side, at, across + outward(side));
            if x < 0 || y < 0 || x >= slots.width as i32 || y >= slots.height as i32 || slots.flags[slots.crossing_at(x, y)] & BLOCKED != 0 {
                break;
            }
            across += outward(side);
        }
        across
    };
    let beyond = |value: i32, from: i32, side: Side| (value - from) * outward(side);
    let middle = |(low, high): (i32, i32)| (low + high).div_euclid(2);
    let mut lines = Vec::new();
    for first in [RIGHT, DOWN, LEFT, UP] {
        let second = OPPOSITE_SIDE[first];
        let (from, to) = (level(0, first), level(1, second));
        if beyond(to, from, first) < 2 * straight {
            continue;
        }
        let ((low_a, high_a), (low_b, high_b)) = (inside(0, first), inside(1, second));
        let (low, high) = (low_a.max(low_b), high_a.min(high_b));
        let middle = middle((low, high));
        let levels = (0..=(high - low)).flat_map(|step| [middle - step, middle + step + 1]).filter(|at| (low..=high).contains(at));
        for at in levels {
            if reach(0, first, at, to - outward(first)) == to - outward(first) {
                lines.push((vec![point_on(first, at, from), point_on(second, at, to)], [first, second]));
            }
        }
    }
    let mut corners = Vec::new();
    for first in [RIGHT, DOWN, LEFT, UP] {
        for second in [RIGHT, DOWN, LEFT, UP].into_iter().filter(|&second| side_axis(second) != side_axis(first)) {
            let (from, to) = (level(0, first), level(1, second));
            let ((low_a, high_a), (low_b, high_b)) = (inside(0, first), inside(1, second));
            let (middle_a, middle_b) = (middle((low_a, high_a)), middle((low_b, high_b)));
            // The far end of a piece reaches at most the far side of the other box, across the side it leaves.
            let far_a = level(1, first);
            let far_b = level(0, second);
            let reach_b: Vec<i32> = (low_b..=high_b).map(|at| reach(1, second, at, far_b)).collect();
            for a in low_a..=high_a {
                let reach_a = reach(0, first, a, far_a);
                for b in low_b..=high_b {
                    // The piece out of the first side runs along to `b`, the piece into the second along to `a`.
                    let clear = beyond(b, from, first) >= straight
                        && beyond(a, to, second) >= straight
                        && beyond(reach_a, b, first) >= 0
                        && beyond(reach_b[(b - low_b) as usize], a, second) >= 0;
                    if clear {
                        let corner = point_on(first, a, b);
                        let line = vec![point_on(first, a, from), corner, point_on(second, b, to)];
                        corners.push(((a - middle_a).abs() + (b - middle_b).abs(), line, [first, second]));
                    }
                }
            }
        }
    }
    corners.sort_by_key(|(distance, _, _)| *distance);
    lines.extend(corners.into_iter().map(|(_, line, sides)| (line, sides)));
    lines
}

/// The route of a line whose end jogs at its port — out of the side, a piece along it, and on the way it came out — with
/// that end slid along its side to the level of the piece after the jog: two bends fewer. None where the level lies
/// beyond the corners or no port fits.
fn jog_slide(router: &mut Router, route: &Route, source: bool) -> Option<Route> {
    if route.points.len() < 4 {
        return None;
    }
    let (side, _) = end_side(router, route, source);
    let point = |index: usize| point_from(route, source, index);
    let way = |a: (i32, i32), b: (i32, i32)| ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let jogs = along(side.1, point(1)) != along(side.1, point(2)) && way(point(0), point(1)) == way(point(2), point(3));
    let place = along(side.1, point(2));
    let (low, high) = side_rule_span(router, side, route.edge);
    if !jogs || !(low..=high).contains(&place) {
        return None;
    }
    moved_route(router, route, &BTreeMap::from([(End { edge: route.edge, source }, place)]))
}

/// The route of a line whose end leaves its side, turns along it and runs on past its node's corner, with that end laid
/// onto the next side of the node — the side that faces the way the line ran along — and out of it straight to where
/// the piece along ended: one bend fewer, and no longer. The end takes the level within the next side's corners
/// (`side_rule_span`) nearest the piece after; the plan spreads it there. None for a relation of a strict fan — its
/// sides are the fan's —, where the piece ends short of the corner by the straight piece of a port, where the route
/// grows longer, where its arrow enters at a dearer price (`Router::entry_arrow`) or no port fits. The last step takes
/// it only where it leaves no label without a strict place (`Missing`).
fn corner_slide(router: &mut Router, route: &Route, source: bool) -> Option<Route> {
    if route.points.len() < 4 || router.strict_sides.get(route.edge).copied().flatten().is_some() {
        return None;
    }
    let ((node, side), _) = end_side(router, route, source);
    let way = turn_of(side, route, source);
    let point = |index: usize| point_from(route, source, index);
    // The piece along the side runs from point 1 to point 2; the next side faces its way.
    let next = [RIGHT, DOWN, LEFT, UP].into_iter().find(|&next| side_axis(next) != side_axis(side) && outward(next) == way)?;
    let level = |side: Side| {
        let node_box = router.slots.node_boxes[node];
        (match side {
            RIGHT => node_box.x1,
            DOWN => node_box.y1,
            LEFT => node_box.x0,
            _ => node_box.y0,
        }) as i32
    };
    let out = across(next, point(2));
    if (out - level(next)) * outward(next) < router.parameters().port_straight {
        return None;
    }
    let (low, high) = side_rule_span(router, (node, next), route.edge);
    let at = along(next, point(3)).clamp(low, high);
    let mut points: Vec<(i32, i32)> = vec![point_on(next, at, level(next)), point_on(next, at, out)];
    points.extend((3..route.points.len()).map(point));
    if !source {
        points.reverse();
    }
    let points = straightened(points)?;
    if points.len() >= route.points.len() || route_length(&points) > route_length(&route.points) {
        return None;
    }
    let start = side_span(router, (node, next)).0;
    let port = router.port_at(node, next, at - start, true)?;
    if !source && router.entry_arrow(port, route.edge) > router.entry_arrow(route.target_port, route.edge) + ARROW_TOLERANCE {
        return None;
    }
    let ports = if source { [port, route.target_port] } else { [route.source_port, port] };
    Some(router.moved_route(route, points, ports))
}

/// The length of a route by its points, rails.
fn route_length(points: &[(i32, i32)]) -> i32 {
    points.windows(2).map(|pair| (pair[1].0 - pair[0].0).abs() + (pair[1].1 - pair[0].1).abs()).sum()
}

/// The routes of the lines that bend more than they need, by the side rule of the module: the obvious route between the
/// two nodes (`obvious_routes`), the slide of an end that jogs at a port of its own (`jog_slide`) and of an end that
/// turns past its node's corner (`corner_slide`), of a line that runs on with no line of its fan at its ports — a fan
/// keeps its trunk; the fewest bends first. Each checked against the routes laid, the line's own aside — the rules of
/// a laid route and no more crossings —; a candidate in `refused` is passed over, and the next is taken.
fn simpler_routes(router: &mut Router, obvious: &mut Obvious, refused: &Refused) -> Vec<(Way, Route)> {
    let routes: Vec<Route> = router.routes.iter().flatten().filter(|route| route.bends > 0).cloned().collect();
    routes.into_iter().filter_map(|route| simpler_route(router, obvious, &route, refused)).collect()
}

/// The ends of the line of `edge` — source, target — that stand at the shared node of a tree that stays whole (C9): a
/// fan the author declared, a strict fan, or an implicit bundle (`hubs::implicit_bundle`) — both ends of the last.
fn tree_ends(router: &Router, edge: usize) -> [bool; 2] {
    let graph = router.graph();
    let own = &graph.edges[edge];
    let at = |node: usize| [own.source == node, own.target == node];
    let mut ends = [false, false];
    let mut add = |more: [bool; 2]| ends = [ends[0] || more[0], ends[1] || more[1]];
    if let Some(fan) = own.fan {
        add(at(graph.fans[fan].common_node));
    }
    if let Some(Some(strict)) = graph.strict_fan_of_edge.get(edge) {
        add(at(graph.strict_fans[*strict].node));
    }
    // A member of an implicit bundle holds both ends: the bundle's port, and the far side facing back across it —
    // unless no mate shares its port: a bundle of one holds nothing, and the plan spreads and orders its ends.
    let bundled = [true, false].into_iter().any(|at_source| crate::hubs::implicit_bundle(graph, &router.slots, edge, at_source).is_some())
        && !crate::hubs::alone_members(graph, &router.slots, &router.routes).contains(&edge);
    add([bundled, bundled]);
    ends
}

/// Whether the end of `route` at its source (`end` 0) or its target runs on together with the line of another relation
/// at its port, and — with `own` — with one of its own trunk group, a fan's trunk whatever the looks of its branches,
/// or with one of its implicit bundle: which its line keeps. Lanes of other trunks part where their line takes a side of its own.
fn runs_on_at(router: &Router, route: &Route, end: usize, own: bool) -> bool {
    let port = if end == 0 { route.source_port } else { route.target_port };
    let mine = End { edge: route.edge, source: end == 0 };
    // Its own: a line of its trunk group, or of its implicit bundle — a bundle stays whole (C9).
    let held_with = |other: &Route| {
        trunk(router, other.edge) == trunk(router, route.edge) || crate::hubs::bundled(router.graph(), &router.slots, route.edge, other.edge)
    };
    router.routes.iter().flatten().filter(|other| other.edge != route.edge).any(|other| {
        [true, false].into_iter().any(|source| {
            let other_port = if source { other.source_port } else { other.target_port };
            other_port == port && (!own || held_with(other)) && run_on_together(router, mine, End { edge: other.edge, source })
        })
    })
}

/// The route of `route`'s line with fewer bends that the side rule finds first (`simpler_routes`), with its way; the
/// ways in `refused` passed over.
fn simpler_route(router: &mut Router, obvious: &mut Obvious, route: &Route, refused: &Refused) -> Option<(Way, Route)> {
    let ports = [route.source_port, route.target_port];
    let nodes = ports.map(|port| router.slots.ports[port].node);
    // A straight line the plan bent there and back (rule 4) keeps its jog against a straight line between its sides, and
    // its ends their places against a slide; an obvious route with a bend from another side it takes as any line does.
    let jogged = router.jogged.contains(&route.edge);
    // A member of a fan — declared or strict — or of an implicit bundle stays on its tree: its end at the tree's shared
    // node keeps its side (C9).
    let tree = tree_ends(router, route.edge);
    let on_tree = tree[0] || tree[1];
    // The side each end stands on now: an end at a tree's shared node keeps it.
    let now = [true, false].map(|source| router.slots.ports[if source { route.source_port } else { route.target_port }].side);
    // An end at a port it shares with a line of its trunk stays: the line takes no obvious route, which moves both ends,
    // and slides only its other end. A block of one look holds its members no more than the score does: a member whose
    // free side gives fewer bends takes it (class 6).
    let own = runs_on_at(router, route, 0, true) || runs_on_at(router, route, 1, true);
    let shared = [runs_on_at(router, route, 0, false), runs_on_at(router, route, 1, false)];
    let mut candidates: Vec<(Way, Route)> = Vec::new();
    let lines = obvious.entry(nodes).or_insert_with(|| obvious_routes(router, nodes));
    let fits = |points: &[(i32, i32)], sides: [Side; 2]| obvious_fits(router, route.edge, nodes, points, sides);
    let lines: Vec<ObviousRoute> = lines.iter().filter(|(points, sides)| fits(points, *sides)).cloned().collect();
    // An obvious route with fewer bends and shorter than the line's (class 6: a longer route with more bends): of two
    // routes as long, the one with more bends — a bundle it runs with, a side it keeps — is the score's balance.
    let simpler = |points: &[(i32, i32)]| points.len() - 2 < route.bends && route_length(points) < route_length(&route.points);
    let keeps_tree = |sides: &[Side; 2]| (0..2).all(|end| !tree[end] || sides[end] == now[end]);
    for (points, sides) in lines.iter().filter(|(points, sides)| !own && keeps_tree(sides) && !(jogged && points.len() == 2) && simpler(points) && !refused.contains(&(route.edge, Way::Obvious(*sides)))) {
        let offsets = [0, 1].map(|end| {
            let point = if end == 0 { points[0] } else { points[points.len() - 1] };
            along(sides[end], point) - side_span(router, (nodes[end], sides[end])).0
        });
        let Some(source) = router.port_at(nodes[0], sides[0], offsets[0], true) else { continue };
        let Some(target) = router.port_at(nodes[1], sides[1], offsets[1], true) else { continue };
        candidates.push((Way::Obvious(*sides), router.moved_route(route, points.clone(), [source, target])));
    }
    for end in [0, 1].into_iter().filter(|&end| !jogged && !shared[end] && !refused.contains(&(route.edge, Way::Slide(end == 0)))) {
        candidates.extend(jog_slide(router, route, end == 0).map(|slide| (Way::Slide(end == 0), slide)));
    }
    for end in [0, 1].into_iter().filter(|&end| !jogged && !tree[end] && !shared[end] && !refused.contains(&(route.edge, Way::Corner(end == 0)))) {
        candidates.extend(corner_slide(router, route, end == 0).map(|slide| (Way::Corner(end == 0), slide)));
    }
    // An end that runs on with other lines at its port — a member of a trunk or of a block — leaves it where another side
    // of its node, free, gives its line fewer bends and a shorter route (class 6): the line laid anew from that side's
    // middle, its other end kept. A branch of a fan — declared, strict or free — keeps its fan whole, and a band keeps
    // the sides the band rules give it: its end and head need the room the picture draws them with.
    let graph = router.graph();
    let in_fan = on_tree || graph.fans.iter().chain(&graph.free_fans).any(|fan| fan.edges.contains(&route.edge));
    if route.bends > 0 && !in_fan && router.band(route.edge).is_none() {
        for end in [0, 1].into_iter().filter(|&end| shared[end]) {
            let (node, own_side) = { let port = &router.slots.ports[ports[end]]; (port.node, port.side) };
            // The line's other end, where the new side's place nearest it lies.
            let far = point_from(route, end == 1, 0);
            for side in (0..crate::slots::SIDES).filter(|&side| side != own_side && !refused.contains(&(route.edge, Way::Side(end == 0, side)))) {
                let (start, _) = side_span(router, (node, side));
                let (low, high) = within_corners(router, (node, side));
                let places: BTreeSet<i32> = [along(side, far).clamp(low, high), (low + high).div_euclid(2)].into();
                let mut laid: Vec<Route> = places
                    .into_iter()
                    .filter_map(|place| {
                        let port = router.port_at(node, side, place - start, true)?;
                        let anew = if end == 0 { [port, ports[1]] } else { [ports[0], port] };
                        router.route_between(route.edge, anew[0], anew[1], route.bends - 1)
                    })
                    .filter(|laid| route_length(&laid.points) < route_length(&route.points))
                    .collect();
                laid.sort_by_key(|laid| route_length(&laid.points));
                candidates.extend(laid.into_iter().map(|laid| (Way::Side(end == 0, side), laid)));
            }
        }
    }
    // A band takes a route only where its last piece holds its head and its reach past the corner before it: a shorter
    // one paints the head over the band's join there (C6).
    if let Some(band) = router.band(route.edge) {
        candidates.retain(|(_, candidate)| candidate.points.len() == 2 || end_piece(candidate, false) >= band.head + 2 * band.reach);
    }
    candidates.sort_by_key(|(_, candidate)| candidate.bends);
    // What the score charges a route beside its crossings that a straight piece may run into: frame borders and the
    // rails outside the author's grid.
    let frames = |router: &Router, points: &[(i32, i32)]| router.slots.frame_rects.iter().map(|frame| crate::score::frame_crossings(points, frame)).sum::<usize>();
    let outside = |router: &Router, points: &[(i32, i32)]| points.windows(2).map(|pair| router.slots.outside_grid(pair[0], pair[1])).sum::<f64>();
    let (before, frames_before, outside_before) = (router.crossings_of(route), frames(router, &route.points), outside(router, &route.points));
    candidates.into_iter().find_map(|(way, candidate)| {
        let laid = router.adopt(&candidate).filter(|candidate| router.compatible(candidate) && router.runs_long_enough(candidate));
        let no_worse = |candidate: &Route| {
            router.crossings_of(candidate) <= before && frames(router, &candidate.points) <= frames_before && outside(router, &candidate.points) <= outside_before
        };
        laid.filter(no_worse).map(|laid| (way, laid))
    })
}

/// Runs the port plan on the routes of `router`, as the module says: the rounds that place every side at once, then,
/// when `full`, the last step — the side rule's obvious routes and what the rounds leave, each by the full test against
/// what the plan has made. The search's form — not `full` — lays no route anew between new ports and takes no last
/// step: where a slide turns a piece back or no port fits at a new place, the sides of its moved ends keep the
/// routing's ports; an end the other lines leave no room for goes back to the routing's place at once. The picture's
/// form is the whole plan. `realign` lays the forks of the routes level after the rounds and after every pass of the
/// last step, so each pass judges the routes as they are drawn.
pub fn plan_ports(router: &mut Router, full: bool, realign: &dyn Fn(&mut Router), missing: Missing) {
    plan_rounds(router, full);
    realign(router);
    if full {
        let mut obvious = Obvious::new();
        // A move of the last step may free a place for a bundle it held: it runs again until it makes nothing.
        for _ in 0..SETTLE_PASSES {
            let settled = settle(router, &mut obvious, router.parameters().part_shared_tracks, missing);
            realign(router);
            if settled.moves.is_empty() && settled.simpler.is_empty() {
                break;
            }
        }
    }
    leave_crowded(router);
}

/// Leaves to the picture the sides whose ends stand nearer on the rails than their reach and the gap need
/// (`Router::end_extent`) — the routing lays them so only where the side holds them spread apart in pixels
/// (`Router::touches_beside`) —: the picture spreads those sides as it spreads every side the plan did not place.
fn leave_crowded(router: &mut Router) {
    if !router.parameters().head_room {
        return;
    }
    let sides = ends_by_side(router);
    let crowded = |router: &Router, side: &NodeSide| {
        let Some(ends) = sides.get(side) else { return false };
        let mut ports: BTreeMap<i32, (usize, Vec<(usize, bool)>)> = BTreeMap::new();
        for &(end, place) in ends {
            ports.entry(place).or_insert_with(|| (end_port(router, end), Vec::new())).1.push((end.edge, end.source));
        }
        let extents: Vec<(i32, (f64, f64))> = ports.into_iter().map(|(place, (port, ends))| (place, router.end_extent(port, ends))).collect();
        extents.windows(2).any(|pair| f64::from(pair[1].0 - pair[0].0) < pair[0].1.1 + pair[1].1.0 - HEAD_TOLERANCE)
    };
    let left: Vec<NodeSide> = router.planned.iter().filter(|side| crowded(router, side)).copied().collect();
    for side in left {
        router.planned.remove(&side);
    }
}

/// The passes of the last step at most.
const SETTLE_PASSES: usize = 4;

/// The rounds of the plan: every side placed at once, the ends refused stepped back, until a round holds.
fn plan_rounds(router: &mut Router, full: bool) {
    router.jogged.clear();
    // The routing's state: every round is laid over it, and it comes back when no plan holds.
    let original: Vec<Option<Route>> = router.routes.clone();
    let lanes = router.lane_snapshot();
    let crossings: Vec<usize> = original.iter().map(|route| route.as_ref().map_or(0, |route| router.crossings_of(route))).collect();
    let forks = misaligned(router);
    let mut left_out: BTreeSet<NodeSide> = BTreeSet::new();
    let mut pinned: BTreeMap<End, i32> = BTreeMap::new();
    // An end refused at a place `to` steps a rail back toward the routing's — in the search's form back to the
    // routing's at once, as does an end whose line crosses more or forks off level (no `to`) —; one refused at the
    // routing's leaves its side to the routing.
    let routed_place = |router: &Router, end: End| end_side(router, original[end.edge].as_ref().expect("a moved relation is routed"), end.source);
    let step_back = |router: &Router, end: End, to: Option<i32>, pinned: &mut BTreeMap<End, i32>, left_out: &mut BTreeSet<NodeSide>| {
        let (side, from) = routed_place(router, end);
        if pinned.get(&end) == Some(&from) {
            left_out.insert(side);
        } else {
            pinned.insert(end, match to {
                Some(to) if full => to - (to - from).signum(),
                _ => from,
            });
        }
    };
    let mut laid = false;
    for _ in 0..ROUNDS {
        router.routes.clone_from(&original);
        let (moved, placed) = plan(router, &left_out, &pinned, false, &Parted::new());
        // The sides of the moved ends of every relation.
        let mut sides_of: BTreeMap<usize, Vec<NodeSide>> = BTreeMap::new();
        for &end in moved.keys() {
            sides_of.entry(end.edge).or_default().push(side_of(router, end).0);
        }
        let mut routes = Vec::new();
        let mut broken = BTreeSet::new();
        for (&edge, sides) in &sides_of {
            // The routes stand as the routing laid them until they are laid again.
            let route = original[edge].as_ref().expect("a moved relation is routed");
            // A slide that turns a piece back is laid anew between the new ports.
            let laid = moved_route(router, route, &moved).or_else(|| {
                if !full {
                    return None;
                }
                let ports = moved_ports(router, route, &moved)?;
                router.route_between(edge, ports[0], ports[1], bends_allowed(router, route, &moved))
            });
            match laid {
                Some(route) => routes.push(route),
                None => broken.extend(sides.iter().copied()),
            }
        }
        if !broken.is_empty() {
            left_out.extend(broken);
            continue;
        }
        if routes.is_empty() {
            // Every end stands where the plan places it — routes it planned before, taken over —: its sides stand as
            // placed, priced as the plan prices them, and the picture spreads them no more.
            mark_extra_ports(router, &placed);
            router.planned = placed;
            break;
        }
        laid = true;
        // A line that cannot lie at its new places keeps the routing's ports, and the sides are placed about it; one
        // that cannot even so leaves its sides to the routing.
        let ports: BTreeMap<usize, [usize; 2]> = routes.iter().map(|route| (route.edge, [route.source_port, route.target_port])).collect();
        let mut failed = router.relay(routes, &original, &lanes);
        // A moved route the others leave no room for is laid anew between its new ports once all the others lie, where
        // it bends no more than the routing's.
        if full {
            failed.retain(|&(edge, _)| {
                let bends = original[edge].as_ref().map_or(0, |route| bends_allowed(router, route, &moved));
                let Some(route) = router.route_between(edge, ports[&edge][0], ports[&edge][1], bends) else { return true };
                router.commit(route);
                false
            });
        }
        if !failed.is_empty() {
            for (edge, blame) in failed {
                let ends: Vec<(End, i32)> = ends_of(&moved, edge).map(|(&end, &to)| (end, to)).collect();
                let blamed: Vec<(End, i32)> = ends.iter().copied().filter(|(end, _)| blame[usize::from(!end.source)]).collect();
                for (end, to) in if blamed.is_empty() { ends } else { blamed } {
                    step_back(router, end, Some(to), &mut pinned, &mut left_out);
                }
            }
            continue;
        }
        // A line that crosses more than the routing's did keeps the routing's ports; so do the lines that now join a
        // trunk at two levels a rail or two apart where they did not, at the ends where they join it.
        let mut worse: BTreeSet<End> = BTreeSet::new();
        for &edge in sides_of.keys() {
            if router.routes[edge].as_ref().map_or(0, |route| router.crossings_of(route)) > crossings[edge] {
                worse.extend(ends_of(&moved, edge).map(|(&end, _)| end));
            }
        }
        for split in router.offset_forks() {
            if forks.contains(&ordered((split.straight_edge, split.turning_edge))) {
                continue;
            }
            for edge in [split.straight_edge, split.turning_edge] {
                let at_join = End { edge, source: !split.from_source };
                worse.extend(if moved.contains_key(&at_join) { vec![at_join] } else { ends_of(&moved, edge).map(|(&end, _)| end).collect() });
            }
        }
        if worse.is_empty() {
            let mut sides: BTreeSet<NodeSide> = sides_of.values().flatten().copied().collect();
            sides.extend(placed.iter().copied());
            mark_extra_ports(router, &sides);
            router.planned = placed;
            router.jogged = sides_of.keys().copied().filter(|&edge| original[edge].as_ref().is_some_and(|route| jogs(router, route, &moved))).collect();
            return;
        }
        for end in worse {
            step_back(router, end, None, &mut pinned, &mut left_out);
        }
    }
    if laid {
        router.relay(Vec::new(), &original, &lanes);
    } else {
        router.routes.clone_from(&original);
    }
}

/// The ends of the relation `edge` among `ends`.
fn ends_of<T>(ends: &BTreeMap<End, T>, edge: usize) -> std::collections::btree_map::Range<'_, End, T> {
    ends.range(End { edge, source: false }..=End { edge, source: true })
}

/// A pair of relations, the lower first.
fn ordered((first, second): (usize, usize)) -> (usize, usize) {
    (first.min(second), first.max(second))
}

/// The pairs of relations that join a trunk at two levels a rail or two apart (`Router::misaligned_forks`).
fn misaligned(router: &Router) -> BTreeSet<(usize, usize)> {
    router.misaligned_forks().into_iter().map(ordered).collect()
}

/// The ports of the sides the plan placed or moved ends on, priced as the routing prices its own
/// (`score.costs.extra_port`): the port nearest the middle of its side is the side's own, every other port in use an
/// extra one — a side of `n` bundles pays for `n − 1` —, whichever ports the routing had opened there.
fn mark_extra_ports(router: &mut Router, sides: &BTreeSet<NodeSide>) {
    for &side in sides {
        let span = side_span(router, side);
        let in_use: BTreeSet<usize> = router
            .routes
            .iter()
            .flatten()
            .flat_map(|route| [route.source_port, route.target_port])
            .filter(|&port| (router.slots.ports[port].node, router.slots.ports[port].side) == side)
            .collect();
        let distance = |port: usize| {
            let port = &router.slots.ports[port];
            (2 * along(port.side, (port.x, port.y)) - span.0 - span.1).abs()
        };
        let own = in_use.iter().copied().min_by_key(|&port| (distance(port), port));
        for port in in_use {
            router.slots.ports[port].extra = Some(port) != own;
        }
    }
}

/// The names of the sides of a node in the words of `genetic check`.
const SIDE_NAMES: [&str; 4] = ["right", "bottom", "left", "top"];

/// Whether the piece after the first turn of the line of the end `first` crosses the piece at the side of the line of
/// `second`, two ends on one side.
fn turns_across(router: &Router, side: Side, first: End, second: End) -> bool {
    let (one, other) = (routed(router, first.edge), routed(router, second.edge));
    if one.points.len() < 3 {
        return false;
    }
    let (turn, onward) = (along(side, point_from(one, first.source, 1)), along(side, point_from(one, first.source, 2)));
    let at = along(side, point_from(other, second.source, 0));
    end_piece(other, second.source) > end_piece(one, first.source) && turn.min(onward) < at && at < turn.max(onward)
}

/// Why a move of the plan's last step cannot be made: the last resort, by kind.
const NO_PORT: &str = "no port fits at the place: a node, a frame's title or its corner stands in its straight piece";
const NO_ROUTE: &str = "no legal route to the place bends no more";
const MORE_CROSSINGS: &str = "the lines cross more there, or one bends more";
const OFF_LEVEL: &str = "a trunk forks off level there";
const SHARED_TRACK: &str = "a line would come onto the track of another relation there";
const SIMPLER_MET: &str = "a route that bends less meets the ends or the lines about it";

/// The ends of one move of the last step and their places: a bundle, or every bundle of a side the plan moves.
type Moves = BTreeMap<End, i32>;

/// The ways of a relation's line the full test refused: the other levels of a way are passed over, and the side rule
/// offers the next way. A way is the sides of the line's two ends, or the slide of one end (`Way`).
type Refused = BTreeSet<(usize, Way)>;

/// A way of a simpler route: an obvious route between two sides, the slide of the end that jogs — at the source or at
/// the target —, or the line laid anew from another side of the node of one of its ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    Obvious([Side; 2]),
    Slide(bool),
    Corner(bool),
    Side(bool, Side),
}

/// What the full test keeps from rising over the whole diagram: the crossings of all lines — each counted by both — and
/// the bends of every line.
fn tally(router: &Router) -> (usize, Vec<usize>) {
    let crossings = router.routes.iter().flatten().map(|route| router.crossings_of(route)).sum();
    (crossings, router.routes.iter().map(|route| route.as_ref().map_or(0, |route| route.bends)).collect())
}

/// Whether the lines laid anew about a move cross more, or one of them bends more, than `before` (`tally`).
fn worse_about(router: &Router, before: &(usize, Vec<usize>), moved: &BTreeSet<usize>) -> bool {
    let (crossings, bends) = tally(router);
    crossings > before.0 || bends.iter().zip(&before.1).enumerate().any(|(edge, (now, was))| !moved.contains(&edge) && now > was)
}

/// The full test of a move (`try_moves`): the moved lines lie by the rules of a laid route — a slide, else a route laid
/// anew between the new ports —, each bends no more and crosses no more than it did, no trunk forks off level that
/// did not, and, when `part`, no line comes onto the track of another relation (`one_tracks`): the plan parts lines, it
/// never joins them. The move stays when it holds; else the routes come back.
fn try_moves(router: &mut Router, moved: &Moves, part: bool) -> Result<(), &'static str> {
    let saved = router.routes.clone();
    let lanes = router.lane_snapshot();
    let forks = misaligned(router);
    let edges: BTreeSet<usize> = moved.keys().map(|end| end.edge).collect();
    let whole = tally(router);
    let shared: BTreeSet<End> = one_tracks(router).into_keys().collect();
    let mut before = BTreeMap::new();
    let (mut slides, mut search, mut ports) = (Vec::new(), Vec::new(), BTreeMap::new());
    for &edge in &edges {
        let route = saved[edge].as_ref().expect("a moved relation is routed");
        before.insert(edge, (bends_allowed(router, route, moved), router.crossings_of(route)));
        ports.insert(edge, moved_ports(router, route, moved).ok_or(NO_PORT)?);
        match moved_route(router, route, moved) {
            Some(slide) => slides.push(slide),
            None => search.push(edge),
        }
    }
    let held = || -> Result<(), &'static str> {
        let mut failed: Vec<usize> = router.relay(slides, &saved, &lanes).into_iter().map(|(edge, _)| edge).collect();
        for &edge in &search {
            router.release(edge);
        }
        failed.extend(search);
        for edge in failed {
            router.commit(router.route_between(edge, ports[&edge][0], ports[&edge][1], before[&edge].0).ok_or(NO_ROUTE)?);
        }
        for &edge in &edges {
            let route = router.routes[edge].as_ref().ok_or(NO_ROUTE)?;
            if route.bends > before[&edge].0 {
                return Err(NO_ROUTE);
            }
            if router.crossings_of(route) > before[&edge].1 {
                return Err(MORE_CROSSINGS);
            }
        }
        if !misaligned(router).is_subset(&forks) {
            return Err(OFF_LEVEL);
        }
        if worse_about(router, &whole, &edges) {
            return Err(MORE_CROSSINGS);
        }
        if part && one_tracks(router).keys().any(|end| !shared.contains(end)) {
            return Err(SHARED_TRACK);
        }
        Ok(())
    };
    let result = held();
    if result.is_err() {
        router.relay(Vec::new(), &saved, &lanes);
    }
    result
}

/// The bends of the jog of a straight line whose two ends take two places (`jogs`): once each way.
const JOG_BENDS: usize = 2;

/// The moves the plan's rule still asks of the routes of `router`, by side: each a bundle's ends and the far ends of its
/// straight lines, the ends off their places — on another rail than their even place, which stands within half a rail of
/// the exact one, as the bound of a side's spread holds — or off their ties; the ends in `held` fixed where
/// they stand (`Bundle::fixed`), the others placed about them; the ends of `parted` apart from the lines they shared a
/// track with (`shared_tracks`). With the ends that move to the level of their tie.
fn seen_moves(router: &Router, held: &BTreeMap<End, i32>, parted: &Parted) -> Vec<(NodeSide, Vec<Moves>, BTreeSet<End>)> {
    let (moved, _) = plan(router, &BTreeSet::new(), held, true, parted);
    // The ends an end is tied to: on other nodes (`tied_ends`), and the band its chain runs on to through its own node.
    let links = chain_links(router);
    let ties = |end: End, side: NodeSide| tied_ends(router, end, side).into_iter().map(|(other, _, _)| other).chain(links.get(&end).copied());
    let mut sides: BTreeMap<NodeSide, BTreeMap<(i32, i32), Moves>> = BTreeMap::new();
    let mut tied: BTreeMap<NodeSide, BTreeSet<End>> = BTreeMap::new();
    // The ends that move from one place to one place on a side move together — a bundle is never torn —, where the eye
    // sees one of them off its place or off its tie.
    let mut together: BTreeMap<(NodeSide, i32, i32), (Vec<End>, bool)> = BTreeMap::new();
    for (&end, &place) in &moved {
        let (side, now) = side_of(router, end);
        let on_tie = ties(end, side).any(|other| moved.get(&other).copied().unwrap_or_else(|| side_of(router, other).1) == place);
        let group = together.entry((side, now, place)).or_default();
        group.0.push(end);
        group.1 |= on_tie || parted.contains_key(&end) || place != now;
        if on_tie {
            tied.entry(side).or_default().insert(end);
        }
    }
    // The far end of a straight line follows, and so do the ends that move with it; so does every end tied to a moved
    // one that moves to the same level — the branches that join one trunk from facing sides move as one, or each alone
    // would fork the trunk off level; a band chain through a node moves as one, or it would leave its level.
    let group_of: BTreeMap<End, (NodeSide, i32, i32)> = together.iter().flat_map(|(&key, (ends, _))| ends.iter().map(move |&end| (end, key))).collect();
    for (&(side, now, place), (ends, seen)) in &together {
        if !seen {
            continue;
        }
        let bundle = sides.entry(side).or_default().entry((now, place)).or_default();
        let mut follow: Vec<End> = ends.clone();
        while let Some(end) = follow.pop() {
            if bundle.insert(end, moved[&end]).is_some() {
                continue;
            }
            let far = End { edge: end.edge, source: !end.source };
            if routed(router, end.edge).points.len() == 2 && moved.contains_key(&far) {
                // The far side's moves go with it: its ends make room for the line, or take the room it leaves.
                let far_side = group_of[&far].0;
                follow.extend(together.iter().filter(|&(&(side, _, _), &(_, seen))| side == far_side && seen).flat_map(|(_, (ends, _))| ends.iter().copied()));
                follow.extend(&together[&group_of[&far]].0);
            }
            for other in ties(end, side_of(router, end).0) {
                if moved.get(&other) == Some(&moved[&end]) {
                    follow.extend(&together[&group_of[&other]].0);
                }
            }
        }
    }
    sides.into_iter().map(|(side, bundles)| (side, bundles.into_values().collect(), tied.remove(&side).unwrap_or_default())).collect()
}

/// What the last step of the plan made (`settle`): the obvious routes laid, by relation, with the bends before and
/// after; the moves; and the moves the full test refused — the last resort —, by reason: how many ends, and the first of
/// them with its place and the place refused.
#[derive(Default)]
struct Settled {
    simpler: Vec<(usize, usize, usize)>,
    moves: Vec<Made>,
    refused: BTreeMap<&'static str, (usize, (End, i32, i32))>,
    /// The ends the last step holds where they stand: refused, each counted in `refused`.
    held: BTreeSet<End>,
}

/// A move the last step made: the ends and their new places, their places before, the ends that took the level of
/// their tie, and the ends parted from a shared track by it — moved, or left where they stand by the lines that move
/// away —, each with the relation it shared it with.
struct Made {
    moves: Moves,
    from: BTreeMap<End, i32>,
    tied: BTreeSet<End>,
    parted: Parted,
}

/// A move the full test refused (`settle`): its reason and its ends, each with its place and the place refused; an end
/// tried again leaves it.
type Refusal = (&'static str, Vec<(End, i32, i32)>);

/// The last step of the plan: what its rule still asks — an obvious route the side rule finds free, the ends of a
/// side off their even places or their ties as the eye sees them — is made where the full test holds (`try_moves`):
/// the ends of a side together, else each bundle alone; a bundle that cannot move holds where it stands, fixed
/// (`Bundle::fixed`), and the side's places are taken again about it. A move that changes the ends of a side — a line
/// onto another side, a parting, a tie group's move — lets the bundles held there try their places again. With `part`,
/// a labelled line on a shared track is parted onto a port of its own (`shared_tracks`).
///
/// It ends: every look makes a move or holds a bundle, a bundle is held again only after a move has let it go, and the
/// looks are at most twice the routed relations.
fn settle(router: &mut Router, obvious: &mut Obvious, part: bool, missing: Missing) -> Settled {
    let mut settled = Settled::default();
    let mut held: BTreeMap<End, i32> = BTreeMap::new();
    let mut refusals: Vec<Refusal> = Vec::new();
    let mut refused: Refused = Refused::new();
    let limit = router.routes.iter().flatten().count() * 2;
    let place_of = |router: &Router, end: End| side_of(router, end).1;
    // The bundles held on the sides a move changed try their places again: they leave `held` and their refusals. A
    // straight line moves whole or not at all: an end whose far end stays held stays held too.
    let release = |router: &Router, sides: &BTreeSet<NodeSide>, held: &mut BTreeMap<End, i32>, refusals: &mut Vec<Refusal>| {
        let stays = |end: End| !sides.contains(&side_of(router, end).0);
        let kept: BTreeMap<End, i32> = held
            .iter()
            .filter(|&(&end, _)| {
                let far = End { edge: end.edge, source: !end.source };
                stays(end) || (routed(router, end.edge).points.len() == 2 && held.contains_key(&far) && stays(far))
            })
            .map(|(&end, &place)| (end, place))
            .collect();
        *held = kept;
        for (_, ends) in refusals.iter_mut() {
            ends.retain(|&(end, _, _)| held.contains_key(&end));
        }
    };
    'passes: for _ in 0..limit {
        // The obvious routes first, one at a time: a route the full test refuses gives way to the next of its line.
        let mut routes = simpler_routes(router, obvious, &refused);
        routes.reverse();
        while let Some((way, route)) = routes.pop() {
            let (saved, lanes) = (router.routes.clone(), router.lane_snapshot());
            let (edge, bends) = (route.edge, route.bends);
            let was = saved[edge].as_ref().map_or(0, |route| route.bends);
            let sides: BTreeSet<NodeSide> = [true, false].into_iter().map(|source| end_side(router, &route, source).0).collect();
            let forks = misaligned(router);
            let whole = tally(router);
            // A corner slide leaves no label without a strict place: the piece along the side it takes away may be the
            // one that held it.
            let unplaced = matches!(way, Way::Corner(_)).then(|| missing(router));
            if router.relay(vec![route], &saved, &lanes).is_empty()
                && misaligned(router).is_subset(&forks)
                && !worse_about(router, &whole, &BTreeSet::from([edge]))
                && unplaced.is_none_or(|before| missing(router) <= before)
            {
                mark_extra_ports(router, &sides);
                router.planned.extend(sides.iter().copied());
                let old = saved[edge].as_ref().expect("a relation with an obvious route is routed");
                let changed: BTreeSet<NodeSide> = sides.into_iter().chain([true, false].map(|source| end_side(router, old, source).0)).collect();
                release(router, &changed, &mut held, &mut refusals);
                settled.simpler.push((edge, was, bends));
                continue 'passes;
            }
            router.relay(Vec::new(), &saved, &lanes);
            refused.insert((edge, way));
            routes.extend(simpler_route(router, obvious, saved[edge].as_ref().expect("a relation with an obvious route is routed"), &refused));
        }
        // Then the first side whose ends the eye sees off their places or their ties.
        // A labelled line parted from a shared track stays parted while its side is placed about the bundles held.
        let parted = shared_tracks(router, &held, part);
        let Some((side, bundles, tied)) = seen_moves(router, &held, &parted).into_iter().next() else { break };
        let whole = bundles.len() > 1;
        let mut tries: Vec<(Moves, BTreeSet<End>)> = Vec::new();
        if whole {
            tries.push((bundles.iter().flatten().map(|(&end, &place)| (end, place)).collect(), tied));
        }
        // A bundle alone takes its place with the other ends of its side held where they stand.
        let on_side = ends_by_side(router).remove(&side).unwrap_or_default();
        for bundle in &bundles {
            let mut others = held.clone();
            others.extend(on_side.iter().copied().filter(|(end, _)| !bundle.contains_key(end)));
            let alone = seen_moves(router, &others, &parted).into_iter().find(|(other_side, _, _)| *other_side == side);
            if let Some((_, moves, tied)) = alone {
                tries.extend(moves.into_iter().filter(|moves| moves.keys().any(|end| bundle.contains_key(end))).map(|moves| (moves, tied.clone())));
            }
        }
        // The side's move refused whole, with its reason and its ends: counted when no bundle alone takes its own.
        let mut whole_refused: Option<Refusal> = None;
        for (index, (moves, tied)) in tries.into_iter().enumerate() {
            let sides: BTreeSet<NodeSide> = moves.keys().map(|&end| side_of(router, end).0).collect();
            let from: BTreeMap<End, i32> = moves.keys().map(|&end| (end, place_of(router, end))).collect();
            // The parting of a move: its own ends parted, and the ends parted from the lines it takes away.
            let parted: Parted = parted
                .iter()
                .filter(|&(end, other)| moves.contains_key(end) || moves.keys().any(|moved| moved.edge == *other))
                .map(|(&end, &other)| (end, other))
                .collect();
            let before_moves = router.routes.clone();
            let result = try_moves(router, &moves, part);
            let refusal = |reason: &'static str| (reason, moves.iter().map(|(&end, &to)| (end, from[&end], to)).collect());
            match result {
                Ok(()) => {
                    mark_extra_ports(router, &sides);
                    router.planned.extend(sides.iter().copied());
                    let edges: BTreeSet<usize> = moves.keys().map(|end| end.edge).collect();
                    let jogged: Vec<usize> = edges.into_iter().filter(|&edge| before_moves[edge].as_ref().is_some_and(|route| jogs(router, route, &moves))).collect();
                    router.jogged.extend(jogged);
                    release(router, &sides, &mut held, &mut refusals);
                    settled.moves.push(Made { moves, from, tied, parted });
                    continue 'passes;
                }
                Err(reason) if whole && index == 0 => whole_refused = Some(refusal(reason)),
                // A bundle that cannot move holds where it stands, and the side is placed again about it: its own ends
                // on the side and the far ends of its straight lines. The ends of other sides that followed it go
                // free — their side is placed again about the line held, so a held line never fixes them in an order
                // that crosses it.
                Err(reason) => {
                    let own = |end: &End| {
                        side_of(router, *end).0 == side || {
                            let near = End { edge: end.edge, source: !end.source };
                            routed(router, end.edge).points.len() == 2 && from.contains_key(&near) && side_of(router, near).0 == side
                        }
                    };
                    let (reason, ends) = refusal(reason);
                    refusals.push((reason, ends.into_iter().filter(|(end, _, _)| own(end)).collect()));
                    let kept: Vec<(End, i32)> = from.iter().filter(|(end, _)| own(end)).map(|(&end, &place)| (end, place)).collect();
                    held.extend(kept);
                    continue 'passes;
                }
            }
        }
        refusals.extend(whole_refused);
        for bundle in bundles {
            held.extend(bundle.keys().map(|&end| (end, place_of(router, end))));
        }
    }
    for (reason, ends) in refusals {
        let Some(&first) = ends.first() else { continue };
        settled.refused.entry(reason).or_insert((0, first)).0 += ends.len();
        settled.held.extend(ends.iter().map(|&(end, _, _)| end));
    }
    settled
}

/// The defects of classes 4, 5 and 6 on the routes of `router` — after the plan, or as the routing laid them without
/// it —: what the last step of the plan (`settle`), run once more over them, would still make, where the full test
/// finds the place free (`try_moves`), in the words of `genetic check`; the routes come back after. With the moves the
/// full test refuses — the last resort, no defect — by reason: how many ends, and one of them in words.
///
/// - class 4: two ends of a side whose lines cross by their order there — the piece after the first turn of one crosses
///   the piece at the side of the other — while the order of the plan stands them the other way;
/// - class 5: an end off its even place along its side, as the eye sees it;
/// - class 6: an end off the level of an end it is tied to — a join, or a straight run —, and a line that bends more than
///   the obvious route the side rule finds free;
/// - class 2: a labelled line on a track shared with another relation where a port of its own is free — whatever
///   `routing.part_shared_tracks` says.
pub fn faults(router: &mut Router, missing: Missing) -> (Vec<String>, BTreeMap<&'static str, (usize, String)>) {
    let graph = router.graph();
    let name = |edge: usize| graph.edges[edge].id.as_str();
    let at = |(node, side): NodeSide| format!("the {} side of node {}", SIDE_NAMES[side], graph.nodes[node].id);
    // The pairs of ends whose lines cross by their order at a side.
    let mut crossing: BTreeMap<End, End> = BTreeMap::new();
    for (side, ends) in ends_by_side(router) {
        let bundles = bundles_of(router, side.1, groups_of(router, &ends, &Parted::new()), &BTreeMap::new(), &BTreeMap::new());
        for (index, first) in bundles.iter().enumerate() {
            for second in bundles[index + 1..].iter().filter(|second| second.place != first.place) {
                let (low, high) = if first.place < second.place { (first, second) } else { (second, first) };
                if rank(low) <= rank(high) {
                    continue;
                }
                for &a in &low.ends {
                    for &b in high.ends.iter().filter(|&&b| turns_across(router, side.1, a, b) || turns_across(router, side.1, b, a)) {
                        crossing.insert(a, b);
                    }
                }
            }
        }
    }
    let (saved, lanes, planned, jogged) = (router.routes.clone(), router.lane_snapshot(), router.planned.clone(), router.jogged.clone());
    let settled = settle(router, &mut Obvious::new(), true, missing);
    // The side of an end as the routes stood before the last step.
    let side_before = |end: End| end_side(router, saved[end.edge].as_ref().expect("a moved end is routed"), end.source).0;
    let mut found = Vec::new();
    for (edge, was, bends) in settled.simpler {
        found.push(format!("relation {}: its line bends {was} times where the side rule lays it free with {bends}", name(edge)));
    }
    // The label a relation carries: its own, or its fan's shared one.
    let label = |edge: usize| {
        let fan = router.parameters().label_fan[edge].map(|fan| &graph.fans[fan]);
        fan.map_or(&graph.edges[edge].label, |fan| &fan.label).as_deref().unwrap_or_default().replace('\n', " ")
    };
    for Made { moves, from, tied, parted } in settled.moves {
        // A labelled line left where it stands, parted by the lines that move away.
        for (&end, &other) in parted.iter().filter(|(end, _)| !moves.contains_key(end)) {
            found.push(format!(
                "relation {}: its label «{}» may be read as relation {}'s — their lines share one track out of {} —, where they part with a port of {} free",
                name(end.edge),
                label(end.edge),
                name(other),
                at(side_before(end)),
                name(other)
            ));
        }
        let parting = |edge: usize| parted.iter().any(|(end, &other)| other == edge && !moves.contains_key(end));
        for (&end, &place) in &moves {
            let side = side_before(end);
            let now = from[&end];
            if parting(end.edge) {
                continue;
            }
            found.push(if let Some(other) = parted.get(&end) {
                format!(
                    "relation {}: its label «{}» may be read as relation {}'s — their lines share one track out of {} —, where a port of its own is free at {place} rails",
                    name(end.edge),
                    label(end.edge),
                    name(*other),
                    at(side)
                )
            } else if let Some(other) = crossing.get(&end) {
                format!("relations {} and {}: their lines cross by the order of their ports on {}, which the other order avoids", name(end.edge), name(other.edge), at(side))
            } else if tied.contains(&end) {
                format!("relation {}: its end on {} joins its tie at another level, {now} rails, where the level {place} is free", name(end.edge), at(side))
            } else {
                format!("relation {}: its end on {} stands off its even place, at {now} rails, where {place} is free", name(end.edge), at(side))
            });
        }
    }
    let mut refused: BTreeMap<&'static str, (usize, String)> = settled
        .refused
        .into_iter()
        .map(|(reason, (count, (end, now, place)))| {
            (reason, (count, format!("relation {}: its end on {} stays at {now} rails, not at {place}", name(end.edge), at(side_before(end)))))
        })
        .collect();
    let mut add = |reason: &'static str, count: usize, example: &dyn Fn() -> String| refused.entry(reason).or_insert_with(|| (0, example())).0 += count;
    // A line that bends more than an obvious route between its nodes — that route meets the ends or the lines about it.
    let mut obvious = Obvious::new();
    let bent: Vec<Route> = router.routes.iter().flatten().filter(|route| route.bends > 0).cloned().collect();
    for route in bent {
        let nodes = [route.source_port, route.target_port].map(|port| router.slots.ports[port].node);
        if nodes[0] == nodes[1] || runs_on_at(router, &route, 0, true) || runs_on_at(router, &route, 1, true) {
            continue;
        }
        let lines = obvious.entry(nodes).or_insert_with(|| obvious_routes(router, nodes));
        // As the side rule takes them: shorter than the line.
        let fewest = lines
            .iter()
            .filter(|(points, sides)| obvious_fits(router, route.edge, nodes, points, *sides) && route_length(points) < route_length(&route.points))
            .map(|(points, _)| points.len() - 2)
            .min();
        if let Some(fewest) = fewest.filter(|&fewest| fewest < route.bends) {
            add(SIMPLER_MET, 1, &|| format!("relation {}: its line bends {} times, an obvious route between its nodes {fewest}", name(route.edge), route.bends));
        }
    }
    router.relay(Vec::new(), &saved, &lanes);
    router.planned = planned;
    router.jogged = jogged;
    (found, refused)
}
