//! Occupancy of the slot layout by routes and the rules a finished route must obey to be laid. Routes are
//! built by hub routing (hubs); this module marks the slot layout with them (commit, release), checks them (adopt,
//! compatible, step_allowed, crossing_cost), assembles a fan block along the trunk a hub path finds and aligns
//! forks of a shared segment.
//!
//! Hard rules: a segment belongs to one group (a fan is one group); turns only at a free
//! crossing; passing straight through a foreign turn is forbidden (touching); along a frame border — no,
//! across — yes, without turning; through nodes, frame titles and foreign straight port pieces — no.
//!
//! Shared port: relations leaving one port may run a shared segment from the port
//! to a fork; relations entering one port — from a merge to the port. Once split, a relation does not return to
//! the shared path; once merged, it does not leave it. Entry and exit at one port are forbidden.
//! A segment remembers the exit port and entry port of its routes (port index + 1).
//!
//! A band is a line several rails wide: the rails beside each of its pieces, as far as its reach, are its zone. No
//! line of another group runs along a zone or turns in it; a line crosses it straight. A band itself takes a place
//! only where the rails beside it hold no node, frame title, frame border along it, turn or port piece of another
//! group, and no piece of any group: bands of one group share a track or keep apart.

use crate::graph::{DiagramGraph, FanDirection};
use crate::slots::{
    Axis, BLOCKED, DOWN, HORIZONTAL_FRAME_BAND, LEFT, OPPOSITE_SIDE, PRICED_HORIZONTAL_BAND, PRICED_VERTICAL_BAND, RIGHT,
    SIDES, STEP_X, STEP_Y, Side, SlotLayout, UP, VERTICAL_FRAME_BAND, side_axis, side_step,
};
use crate::routing::multiport::{End, LaneGap};
use crate::settings::ScoreSettings;
use crate::sizes::RailSizes;
use std::collections::{BTreeMap, BTreeSet};
use crate::hashing::{HashMap, HashSet};

const FRAME_BANDS: u8 = HORIZONTAL_FRAME_BAND | VERTICAL_FRAME_BAND;

/// Lengths and places nearer than this are equal, pixels.
const EPSILON: f64 = 1e-6;

/// Routed relation: end ports, crossings in order and bends.
#[derive(Debug)]
pub struct Route {
    pub edge: usize,
    pub group: u32,
    pub source_port: usize,
    pub target_port: usize,
    /// Node, side and offset of a port: they carry a route onto another slot layout.
    pub source_port_key: (usize, usize, i32),
    pub target_port_key: (usize, usize, i32),
    pub source_side: Side,
    pub target_side: Side,
    pub crossings: Vec<usize>,
    /// Bends: start, turns, end — in rails.
    pub points: Vec<(i32, i32)>,
    pub bends: usize,
    pub length: usize,
}

impl Clone for Route {
    fn clone(&self) -> Route {
        Route { crossings: self.crossings.clone(), points: self.points.clone(), ..*self }
    }

    /// The crossings and the points copied into the arrays the route has: the port plan lays its rounds over a saved
    /// state, every route copied back each time.
    fn clone_from(&mut self, source: &Route) {
        let Route { edge, group, source_port, target_port, source_port_key, target_port_key, source_side, target_side, crossings, points, bends, length } = source;
        (self.edge, self.group, self.source_port, self.target_port) = (*edge, *group, *source_port, *target_port);
        (self.source_port_key, self.target_port_key, self.source_side, self.target_side) = (*source_port_key, *target_port_key, *source_side, *target_side);
        self.crossings.clone_from(crossings);
        self.points.clone_from(points);
        (self.bends, self.length) = (*bends, *length);
    }
}

/// Fork on neighbouring rails: the relation going straight turns at `bend`, and its neighbour at fork `fork`.
#[derive(Debug, Clone, Copy)]
pub struct OffsetFork {
    pub straight_edge: usize,
    pub turning_edge: usize,
    pub fork: (i32, i32),
    pub bend: (i32, i32),
    /// Shared exit of the source port; otherwise the shared entry of the target port.
    pub from_source: bool,
}

/// Relation whose segments are checked during rail placement: the relation, its group, end ports, importance and the
/// reach of its band, rails beside its line on each side; 0 for a line.
#[derive(Debug, Clone, Copy)]
pub struct RouteContext {
    pub edge: usize,
    pub group: u32,
    pub source_port: usize,
    pub target_port: usize,
    pub importance: f64,
    pub reach: i32,
}

/// Fan trunk goal: the spine is a rectangle in crossings (a line segment) plus the allowed meeting points.
pub struct TrunkGoal<'g> {
    pub edge: usize,
    pub common_node: usize,
    pub outgoing: bool,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub allowed: &'g dyn Fn(usize) -> bool,
}

/// Port use by a relation: group and direction.
#[derive(Debug, Clone, Copy)]
pub struct PortUse {
    pub edge: usize,
    pub group: u32,
    pub outgoing: bool,
}

/// Router numbers collected from settings.
#[derive(Debug, Clone)]
pub struct RouterParameters {
    /// The router prices a route by the score's price book: length, bends with growth, crossings, arrows, shared ports.
    pub score: ScoreSettings,
    pub port_straight: i32,
    /// `routing.port_plan`: the plan orders the ends of every side by where their lines go, so the routing neither
    /// forbids nor prices a port for a crossing by the node that the order of the ports makes.
    pub port_plan: bool,
    pub min_run: i32,
    /// The clear room a line keeps from the outline of a band, rails — half the stroke of a line and
    /// `render.multiport_gap`.
    pub band_clear_rails: f64,
    /// The clear gap between the strokes of a band and a line beside it, rails — `render.multiport_gap`: a line takes
    /// the last turn of a band into their port only where the band's last piece holds both heads.
    pub band_head_gap: f64,
    /// Half the stroke of a plain line, rails: a band's body beyond it stands on the side.
    pub line_reach: f64,
    /// Per relation, the length of its end piece — [at the source, at the target] —
    /// beyond the straight piece of the port, so the branch of a strict fan holds its own label; empty, none.
    pub branch_rooms: Vec<[i32; 2]>,
    /// The lanes of a multiport laid by the routing, which keeps room for them (`routing.lane_room`); none, the
    /// picture lays them after the routing.
    pub lanes: Option<LaneParameters>,
    /// Per relation, how far it reaches across its side at its ends — [at the source, at the target], rails: a band's
    /// body or head, a line's head — as the picture draws them (`geometry::multiport_reach`), a plain line's stroke
    /// where the graph keeps none. Two ends of a side keep these and the gap apart, or they touch.
    pub end_reach: Vec<[f64; 2]>,
    /// No end at a port nearer the end of another relation on its side than their reach and the gap
    /// (`routing.head_room`): such a port is closed.
    pub head_room: bool,
    /// The trunk of a fan block meets its spine on a branch's level or this far from every branch at least, rails
    /// (`routing.trunk_meeting_rails`), never nearer than `min_run`.
    pub trunk_meeting: i32,
    /// By relation, the length of a straight piece of its own its label needs, rails — along a horizontal piece and
    /// along a vertical one: its shortest wrap with `labels.end_inset` at both ends and the straight piece of a port;
    /// for a relation without a label of its own that carries its fan's shared label (`label_fan`), the room of that
    /// label; none without a label.
    pub label_room: Vec<Option<[f64; 2]>>,
    /// By relation, the fan whose shared label it carries (`blocks::has_shared_label`): it has no label of its own.
    pub label_fan: Vec<Option<usize>>,
    /// The picture's port plan parts the shared tracks of labelled lines (`routing.part_shared_tracks`).
    pub part_shared_tracks: bool,
    /// A band of an implicit bundle takes a straight line free between its nodes in the port plan's last step,
    /// fitted by its drawn half-width (`routing.straight_band_bonus` above 0).
    pub straight_band_bonus: f64,
    /// The side rule keeps a band's reach within the corners (`routing.side_rule_band_reach`).
    pub side_rule_band_reach: bool,
    /// The distance between neighbouring ports of a side, rails (`routing.port_spacing_rails`): two ends nearer crowd
    /// one another.
    pub port_spacing: i32,
}

/// What the routing lays the lanes of a multiport by, as the picture draws them (`multiport::spread_bands`), pixels:
/// the clear gap between two lanes (`render.multiport_gap`), the extra gap beside a band (`render.band_lane_gap`),
/// the room a line of another relation keeps from the stroke of a lane — half the stroke of a line and the gap —,
/// the pixels of a rail and which relations are bands.
#[derive(Debug, Clone)]
pub struct LaneParameters {
    pub lines: f64,
    pub band: f64,
    pub clear: f64,
    /// The room an end of another relation keeps from the stroke of a lane at its port — the head of a line and the
    /// gap —: a port nearer is closed, or the two ends touch.
    pub ends: f64,
    pub rail_pixels: f64,
    pub bands: Vec<bool>,
    /// By line group: how far the widest body of its relations reaches from its middle, pixels; a line of another
    /// group keeps that and `lines` off a lane's stroke. Past the end, a line without a type.
    pub group_bodies: Vec<f64>,
    /// By relation, leaving its port and entering it: the first relation of its look there (`LineKey::compatible`) —
    /// two relations share a lane at a port when these agree.
    pub looks: Vec<[usize; 2]>,
}

/// The lanes of every port at one moment (`Router::lane_snapshot`), to lay routes over again (`Router::relay`).
pub struct LaneSnapshot(BTreeMap<usize, LaidLanes>);

/// The lanes of one port as the routing laid them: by end — the relation, whether it leaves the port, the place of
/// its lane across the port (pixels, to the right walking from the port) and how far it runs with the bundle from
/// the port (pixels) —, and the crossings the room of the lanes covers, by the axis of the pieces beside them.
#[derive(Debug, Clone, Default)]
struct LaidLanes {
    ends: Vec<(usize, bool, f64, f64)>,
    cells: Vec<(usize, usize)>,
}

impl RouterParameters {
    pub fn new(graph: &DiagramGraph, sizes: &RailSizes, settings: &crate::settings::Settings) -> RouterParameters {
        let gap = settings.render.multiport_gap;
        RouterParameters {
            score: settings.score.clone(),
            port_straight: sizes.port_straight,
            port_plan: settings.routing.port_plan,
            min_run: sizes.min_run,
            band_clear_rails: (crate::looks::RELATION_WIDTH / 2.0 + gap) / sizes.rail_pixels,
            band_head_gap: gap / sizes.rail_pixels,
            line_reach: crate::looks::RELATION_WIDTH / 2.0 / sizes.rail_pixels,
            head_room: settings.routing.head_room,
            trunk_meeting: settings.routing.trunk_meeting_rails.max(sizes.min_run),
            part_shared_tracks: settings.routing.part_shared_tracks,
            straight_band_bonus: settings.routing.straight_band_bonus,
            side_rule_band_reach: settings.routing.side_rule_band_reach,
            port_spacing: settings.routing.port_spacing_rails,
            label_room: graph
                .edges
                .iter()
                .enumerate()
                .map(|(index, edge)| {
                    let fan = label_fan(graph, index).map(|fan| &graph.fans[fan]);
                    let (label, technology) = fan.map_or((&edge.label, &edge.technology), |fan| (&fan.label, &fan.technology));
                    let shapes = sizes.edge_label_shapes(label.as_deref(), technology.as_deref());
                    let along = |horizontal: bool| shapes.iter().map(|shape| if horizontal { shape.width } else { shape.height }).reduce(f64::min);
                    let room = |length: f64| length + 2.0 * settings.labels.end_inset + f64::from(sizes.port_straight);
                    Some([room(along(true)?), room(along(false)?)])
                })
                .collect(),
            label_fan: (0..graph.edges.len()).map(|edge| label_fan(graph, edge)).collect(),
            end_reach: (0..graph.edges.len())
                .map(|edge| {
                    let reach = graph.lane_reach.get(edge).copied().unwrap_or([crate::looks::RELATION_WIDTH / 2.0; 2]);
                    reach.map(|pixels| pixels / sizes.rail_pixels)
                })
                .collect(),
            branch_rooms: crate::flows::strict_branch_rooms(graph, sizes, settings),
            lanes: (settings.routing.lane_room && gap > 0.0 && !graph.lane_reach.is_empty()).then(|| LaneParameters {
                lines: gap,
                band: settings.render.band_lane_gap,
                clear: crate::looks::RELATION_WIDTH / 2.0 + gap,
                ends: crate::looks::plain_half_reach()[1] + gap,
                rail_pixels: sizes.rail_pixels,
                bands: (0..graph.edges.len()).map(|edge| graph.band(edge).is_some()).collect(),
                group_bodies: {
                    let mut bodies = Vec::new();
                    for (edge, data) in graph.edges.iter().enumerate() {
                        let group = data.group as usize;
                        if bodies.len() <= group {
                            bodies.resize(group + 1, crate::looks::RELATION_WIDTH / 2.0);
                        }
                        bodies[group] = f64::max(bodies[group], graph.lane_bodies.get(edge).copied().unwrap_or(0.0));
                    }
                    bodies
                },
                looks: {
                    let plain = None;
                    let key = |edge: usize| graph.line_keys.get(edge).unwrap_or(&plain);
                    (0..graph.edges.len())
                        .map(|edge| {
                            [true, false].map(|outgoing| {
                                (0..=edge).find(|&first| crate::looks::LineKey::compatible(key(first), key(edge), outgoing)).unwrap_or(edge)
                            })
                        })
                        .collect()
                },
            }),
        }
    }
}

/// Occupancy of the slot layout by routes. The arrays of two are by axis (`axis`): a horizontal segment or piece,
/// then a vertical one.
#[derive(Default)]
struct Occupancy {
    /// By the segment starting at a crossing: the first group on it, how many routes, the exit and the entry port its
    /// routes share.
    owner: [Vec<u32>; 2],
    count: [Vec<u16>; 2],
    exit_port: [Vec<u32>; 2],
    entry_port: [Vec<u32>; 2],
    /// The source node and the target node every route on the segment shares, node index + 1; 0 when they differ. A
    /// route may join a segment only where it shares one of them: lines on one piece are a fan out of one node or into
    /// one node, never a bus of several sources and several targets.
    source_node: [Vec<u32>; 2],
    target_node: [Vec<u32>; 2],
    /// Group passing a crossing straight along an axis or turning at it.
    straight: [Vec<u32>; 2],
    turning: Vec<u32>,
    straight_count: [Vec<u16>; 2],
    turning_count: Vec<u16>,
    /// Straight piece of an occupied port: port index + 1.
    stub_port: Vec<u32>,
    stub_count: Vec<u16>,
    /// The zones of bands beside their horizontal and their vertical pieces: the group of the band, `MIXED_ZONE`
    /// where bands of two groups meet. Empty when no relation is a band.
    zone: [Vec<u32>; 2],
    /// The crossings written since the last `reset`, each once, and their marks: the only ones it must empty.
    touched: Vec<usize>,
    marked: Vec<bool>,
}

/// The index of the per-axis arrays of the occupancy for a horizontal piece or a vertical one.
/// The fan whose shared label the relation `edge` carries: it has no label of its own (`blocks::has_shared_label`).
fn label_fan(graph: &DiagramGraph, edge: usize) -> Option<usize> {
    if graph.edges[edge].has_label() {
        return None;
    }
    (0..graph.fans.len()).find(|&fan| graph.fans[fan].edges.contains(&edge) && crate::blocks::has_shared_label(graph, fan))
}

fn axis(horizontal: bool) -> usize {
    if horizontal { Axis::Right as usize } else { Axis::Down as usize }
}

/// The same for the segment between two neighbouring crossings.
fn segment_axis(a: usize, b: usize) -> usize {
    axis(a.abs_diff(b) == 1)
}

/// The zone of bands of two groups: foreign to every group.
const MIXED_ZONE: u32 = u32::MAX;

/// A change `Router::rollback` undoes: the occupancy at a crossing as it was, a port use added, a route replaced.
#[derive(Clone)]
enum Undo {
    Crossing(usize, [[u32; 2]; 6], [u32; 2], [[u16; 2]; 2], [u16; 2]),
    Zone(usize, [u32; 2]),
    Lanes(usize, Option<LaidLanes>),
    PortUse(usize),
    Route(usize, Option<Route>),
}

impl Occupancy {
    /// Every field at a crossing, to put back later.
    fn saved(&self, index: usize) -> Undo {
        let wide = [&self.owner, &self.exit_port, &self.entry_port, &self.straight, &self.source_node, &self.target_node]
            .map(|by_axis| by_axis.each_ref().map(|values| values[index]));
        let narrow = [&self.count, &self.straight_count].map(|by_axis| by_axis.each_ref().map(|values| values[index]));
        Undo::Crossing(index, wide, [self.turning[index], self.stub_port[index]], narrow, [self.turning_count[index], self.stub_count[index]])
    }

    /// Marks the crossing `index` as written.
    fn touch(&mut self, index: usize) {
        if !self.marked[index] {
            self.marked[index] = true;
            self.touched.push(index);
        }
    }

    fn restore(&mut self, index: usize, wide: [[u32; 2]; 6], single: [u32; 2], narrow: [[u16; 2]; 2], single_narrow: [u16; 2]) {
        let by_axes = [&mut self.owner, &mut self.exit_port, &mut self.entry_port, &mut self.straight, &mut self.source_node, &mut self.target_node];
        for (by_axis, values) in by_axes.into_iter().zip(wide) {
            [by_axis[0][index], by_axis[1][index]] = values;
        }
        for (by_axis, values) in [&mut self.count, &mut self.straight_count].into_iter().zip(narrow) {
            [by_axis[0][index], by_axis[1][index]] = values;
        }
        [self.turning[index], self.stub_port[index]] = single;
        [self.turning_count[index], self.stub_count[index]] = single_narrow;
    }

    /// `bands` — some relation is a band: the zones are kept. The arrays of the last occupancy dropped on this thread
    /// are taken when there are any: emptied, they ask the allocator for no fresh pages.
    fn new(size: usize, bands: bool) -> Occupancy {
        let mut occupancy = SPARE_OCCUPANCY.with_borrow_mut(Option::take).unwrap_or_default();
        occupancy.reset(size, bands);
        occupancy
    }

    /// Every crossing empty, `size` of them: the occupancy as `new` makes it. Only the crossings written are emptied.
    fn reset(&mut self, size: usize, bands: bool) {
        fn empty<T: Copy + Default>(values: &mut Vec<T>, touched: &[usize], size: usize) {
            for &index in touched {
                if let Some(value) = values.get_mut(index) {
                    *value = T::default();
                }
            }
            values.truncate(size);
            values.resize(size, T::default());
        }
        let touched = std::mem::take(&mut self.touched);
        let zones = if bands { size } else { 0 };
        self.zone.iter_mut().for_each(|values| empty(values, &touched, zones));
        for by_axis in [&mut self.owner, &mut self.exit_port, &mut self.entry_port, &mut self.straight, &mut self.source_node, &mut self.target_node] {
            by_axis.iter_mut().for_each(|values| empty(values, &touched, size));
        }
        for by_axis in [&mut self.count, &mut self.straight_count] {
            by_axis.iter_mut().for_each(|values| empty(values, &touched, size));
        }
        [&mut self.turning, &mut self.stub_port].into_iter().for_each(|values| empty(values, &touched, size));
        [&mut self.turning_count, &mut self.stub_count].into_iter().for_each(|values| empty(values, &touched, size));
        empty(&mut self.marked, &touched, size);
        self.touched = touched;
        self.touched.clear();
    }
}

thread_local! {
    /// The arrays of the last occupancy dropped on this thread, for the next one (`Occupancy::new`): an evaluation
    /// builds a router, and a relay of the port plan rebuilds its occupancy, many times a second.
    static SPARE_OCCUPANCY: std::cell::RefCell<Option<Occupancy>> = const { std::cell::RefCell::new(None) };
}

impl Drop for Occupancy {
    fn drop(&mut self) {
        if self.owner[0].capacity() == 0 {
            return;
        }
        // Kept only where none is: a spare replaced would drop inside the borrow.
        let _ = SPARE_OCCUPANCY.try_with(|spare| {
            if let Ok(mut spare) = spare.try_borrow_mut()
                && spare.is_none()
            {
                *spare = Some(std::mem::take(self));
            }
        });
    }
}

pub struct Router<'a> {
    graph: &'a DiagramGraph,
    pub slots: SlotLayout,
    parameters: &'a RouterParameters,
    occupancy: Occupancy,
    pub port_uses: Vec<Vec<PortUse>>,
    pub routes: Vec<Option<Route>>,
    /// Relations whose first turn takes the rail nearer to the source: see `evaluation::evaluate_within`.
    pub split_at_source: HashSet<usize>,
    /// Members of fan trees with a trunk offset (`Laying::trunk_offsets`): the rails and whether the fan goes into its
    /// shared node; see `hubs::realize`.
    pub trunk_offsets: HashMap<usize, (i32, bool)>,
    /// Bands no corridor held whole, routed again as lines: no reach beside them, no room for the head on the last
    /// piece. The score charges `band_narrow` for each.
    pub narrow_bands: HashSet<usize>,
    /// Changes since `mark`, while a fan tree tries its shapes: `rollback` undoes them.
    journal: Option<Vec<Undo>>,
    /// The mates of each relation in its bundles — at its source, at its target (`bundles::mates`); empty, no
    /// relation pays for leaving a bundle.
    pub bundle_mates: Vec<[Vec<usize>; 2]>,
    /// The line groups the implicit bundles join for this slot layout (`hubs::bundle_groups`): by the graph's
    /// group of a relation — line group or trunk group —, the group it routes as; a group not here routes as itself.
    pub bundle_groups: HashMap<u32, u32>,
    /// The members of implicit bundles decided in this evaluation (`hubs::SingleRouting::bundle_route_pin`): the
    /// sides each takes, and true for one that goes alone, on the sides of its own best free route.
    pub bundle_sides: HashMap<usize, ([Side; 2], bool)>,
    /// By relation, the sides a relation of a strict fan leaves and enters by (`flows::strict_sides`): the port plan
    /// moves none of its ends onto another side; empty — no strict fan.
    pub strict_sides: Vec<Option<[Side; 2]>>,
    /// The hub steps — relation, hub, direction — where a relation found no room on rails (`hubs::laid`): the
    /// corridors that take a rail when it stays unrouted (`routing.line_rails_rounds`).
    pub stuck: std::cell::RefCell<Vec<(usize, usize, usize)>>,
    /// The routing may still take rails (`routing.line_rails_rounds`): a corridor is never full to a band, so a band
    /// whose way found no room on the rails of a corridor is stuck there rather than sent round another way
    /// (`hubs::laid`).
    pub widen_corridors: bool,
    /// The fans whose lawful shapes all got stuck on a corridor's rails while the routing may still take rails
    /// (`hubs::shape_attempts`): their members count as unrouted, and their corridors take rails, as a band's do.
    pub stuck_fans: std::cell::RefCell<Vec<usize>>,
    /// The lanes of every multiport as laid (`RouterParameters::lanes`), by port.
    lanes: BTreeMap<usize, LaidLanes>,
    /// By axis and crossing: the port + 1 whose lanes take the room there beside a piece along that axis; 0 — none.
    /// Empty when the routing lays no lanes.
    lane_room: [Vec<u32>; 2],
    /// The lanes `compatible` laid for a route — the change of the occupancy they were laid on, the port, the route's
    /// relation and crossings —, which `commit` takes when it lays that route on the same occupancy.
    lane_cache: std::cell::RefCell<Vec<(u64, usize, usize, Vec<usize>, LaidLanes)>>,
    /// Counts the changes of the occupancy: commits, releases and rollbacks.
    changes: u64,
    /// The sides of nodes whose ends the port plan placed (`port_plan`): the picture spreads only the others.
    pub planned: BTreeSet<(usize, Side)>,
    /// The straight lines the port plan bent there and back, their ends at two levels (`port_plan`, rule 4): the side
    /// rule does not lay them straight again.
    pub jogged: BTreeSet<usize>,
    /// By relation, its implicit bundle at its source and at its target (`hubs::implicit_bundle`): a matter of the
    /// graph and the slots alone, which a router keeps for its life — computed once, at the first question.
    implicit_bundles: std::cell::OnceCell<Vec<[Option<(usize, Vec<usize>)>; 2]>>,
}

impl<'a> Router<'a> {
    pub fn new(
        graph: &'a DiagramGraph,
        slots: SlotLayout,
        parameters: &'a RouterParameters,
    ) -> Router<'a> {
        let crossings = slots.crossing_count();
        Router {
            graph,
            occupancy: Occupancy::new(crossings, !graph.band_rails.is_empty()),
            port_uses: vec![Vec::new(); slots.ports.len()],
            routes: vec![None; graph.edges.len()],
            slots,
            parameters,
            split_at_source: HashSet::default(),
            trunk_offsets: HashMap::default(),
            narrow_bands: HashSet::default(),
            journal: None,
            bundle_mates: Vec::new(),
            bundle_groups: HashMap::default(),
            bundle_sides: HashMap::default(),
            strict_sides: Vec::new(),
            stuck: std::cell::RefCell::new(Vec::new()),
            stuck_fans: std::cell::RefCell::new(Vec::new()),
            widen_corridors: false,
            lanes: BTreeMap::new(),
            lane_room: match parameters.lanes {
                Some(_) => [vec![0; crossings], vec![0; crossings]],
                None => [Vec::new(), Vec::new()],
            },
            lane_cache: std::cell::RefCell::new(Vec::new()),
            changes: 0,
            planned: BTreeSet::new(),
            jogged: BTreeSet::new(),
            implicit_bundles: std::cell::OnceCell::new(),
        }
    }

    /// The implicit bundle of a relation at one end (`hubs::implicit_bundle`) on this router's slots: its side and its
    /// members.
    pub fn implicit_bundle(&self, edge: usize, at_source: bool) -> Option<&(usize, Vec<usize>)> {
        let bundles = self.implicit_bundles.get_or_init(|| {
            (0..self.graph.edges.len())
                .map(|edge| [true, false].map(|at_source| crate::routing::hubs::implicit_bundle(self.graph, &self.slots, edge, at_source)))
                .collect()
        });
        bundles[edge][usize::from(!at_source)].as_ref()
    }

    /// Whether two relations are one implicit bundle at an end they share, on this router's slots: one trunk, never
    /// parted.
    pub fn bundled(&self, edge: usize, other: usize) -> bool {
        [true, false].into_iter().any(|at_source| self.implicit_bundle(edge, at_source).is_some_and(|(_, members)| members.contains(&other)))
    }

    /// Starts or continues the record of changes: the routes committed from here on can be taken back all at once
    /// by `rollback` with the returned mark.
    pub fn mark(&mut self) -> usize {
        self.journal.get_or_insert_with(Vec::new).len()
    }

    /// Takes back every change since the mark: the occupancy, the port uses and the routes are as they were.
    pub fn rollback(&mut self, mark: usize) {
        let Some(mut journal) = self.journal.take() else {
            return;
        };
        while journal.len() > mark {
            match journal.pop().expect("the journal is longer than the mark") {
                Undo::Crossing(index, wide, single, narrow, single_narrow) => self.occupancy.restore(index, wide, single, narrow, single_narrow),
                Undo::Zone(index, zones) => [self.occupancy.zone[0][index], self.occupancy.zone[1][index]] = zones,
                Undo::Lanes(port, lanes) => self.set_lanes(port, lanes),
                Undo::PortUse(port) => {
                    self.port_uses[port].pop();
                }
                Undo::Route(edge, route) => self.routes[edge] = route,
            }
        }
        self.journal = Some(journal);
        self.changes += 1;
    }

    /// Crossings where a laid route passes straight across a line of another group passing straight.
    pub fn crosses_others(&self, route: &Route) -> bool {
        let occupancy = &self.occupancy;
        route.crossings.windows(3).any(|three| {
            let (horizontal_in, horizontal_out) = (three[0].abs_diff(three[1]) == 1, three[1].abs_diff(three[2]) == 1);
            let across = occupancy.straight[axis(!horizontal_in)][three[1]];
            horizontal_in == horizontal_out && across != 0 && across != route.group
        })
    }

    /// Whether changes are being recorded since a mark.
    pub fn journaling(&self) -> bool {
        self.journal.is_some()
    }

    /// Ends the record of changes: what was committed stays.
    pub fn end_journal(&mut self) {
        self.journal = None;
    }

    /// Number of routes on the horizontal and vertical segment starting at a crossing.
    pub fn segment_route_count(&self, segment: usize, horizontal: bool) -> u16 {
        self.occupancy.count[axis(horizontal)][segment]
    }

    /// Groups passing a crossing horizontally and vertically.
    pub fn straight_groups_at(&self, crossing: usize) -> (u32, u32) {
        (self.occupancy.straight[0][crossing], self.occupancy.straight[1][crossing])
    }

    pub(crate) fn graph(&self) -> &'a DiagramGraph {
        self.graph
    }

    /// The band of a relation as the routing keeps it: none for a line, and for a band routed as a line. Its reach is
    /// the rails a line of another group must keep off by the band's real width: a line one rail further stands clear
    /// of its outline by the stroke of a line and the multiport gap.
    pub(crate) fn band(&self, edge: usize) -> Option<crate::looks::BandRails> {
        let band = self.graph.band(edge).filter(|_| !self.narrow_bands.contains(&edge))?;
        let clear = self.parameters.band_clear_rails;
        Some(crate::looks::BandRails { reach: ((band.half + clear).ceil() as i32 - 1).clamp(1, band.reach), ..band })
    }

    /// The shortest end piece of a relation at its source or its target: the straight piece of the port, or the
    /// branch of a strict fan that holds its label (`RouterParameters::branch_rooms`).
    pub(crate) fn end_piece(&self, edge: usize, at_target: bool) -> i32 {
        let room = self.parameters.branch_rooms.get(edge).map_or(0, |rooms| rooms[at_target as usize]);
        self.parameters.port_straight.max(room)
    }

    pub(crate) fn parameters(&self) -> &'a RouterParameters {
        self.parameters
    }

    /// The line group a relation routes as: its own, or its implicit bundle's (`bundle_groups`).
    pub(crate) fn line_group(&self, edge: usize) -> u32 {
        let group = self.graph.edges[edge].group;
        self.bundle_groups.get(&group).copied().unwrap_or(group)
    }

    /// The trunk group whose hub edges a relation holds: its own (`DiagramGraph::trunk_group`), or its bundle's.
    pub(crate) fn trunk_group(&self, edge: usize) -> u32 {
        let group = self.graph.trunk_group(edge);
        self.bundle_groups.get(&group).copied().unwrap_or(group)
    }

    pub(crate) fn importance(&self, edge: usize) -> f64 {
        self.parameters.score.importance(self.graph, edge)
    }

    /// Port cost for a relation: the arrow of the entry side, a port shared with a foreign group.
    pub(crate) fn port_cost(&self, port_id: usize, edge: usize, outgoing: bool) -> f64 {
        let port = &self.slots.ports[port_id];
        let graph_edge = &self.graph.edges[edge];
        let mut cost = if outgoing { 0.0 } else { self.entry_arrow(port_id, edge) };
        // An extra port costs while no relation uses it: opening it is what is priced.
        if port.extra && self.port_uses[port_id].is_empty() {
            cost += self.parameters.score.costs.extra_port;
        }
        let ordered = self.parameters.port_plan;
        if (!ordered && self.crosses_by_the_node(port_id, edge, outgoing, false)) || self.touches_beside(port_id, edge, outgoing, false) {
            return f64::INFINITY;
        }
        // A line past a routed line of the side that does not head out of its way crosses it by the node: the
        // crossing the score will charge is paid here, where the port is chosen — without the port plan, which orders
        // the ends so.
        if !ordered && self.crosses_by_the_node(port_id, edge, outgoing, true) {
            cost += self.parameters.score.costs.crossing * self.importance(edge);
        }
        cost += self.off_bundle_cost(port_id, edge, outgoing);
        cost += self.band_chain_cost(port_id, edge, outgoing);
        cost += self.fan_port_cost(port_id, edge, outgoing);
        for port_use in &self.port_uses[port_id] {
            if port_use.group == graph_edge.group {
                continue;
            }
            // Entry and exit at one port are forbidden. Several exits or entries share the port at a cost, a higher
            // one for relations of the same pair of nodes: lines going together would read as one relation.
            if port_use.outgoing != outgoing {
                return f64::INFINITY;
            }
            // A band's port holds bands alone: a thin line never takes it, nor a band a port a thin line holds — a fan
            // of bands keeps its one port whole, no thin line inside it. Bands of two looks share a port
            // side by side.
            if self.graph.band(edge).is_some() != self.graph.band(port_use.edge).is_some() {
                return f64::INFINITY;
            }
            // Lines of one pair of nodes going together would read as one relation; other groups share for free.
            if self.graph.same_node_pair(edge, port_use.edge) {
                cost += self.parameters.score.costs.parallel_shared_port;
            }
        }
        cost
    }

    /// A port of the shared node of a fan of bands that the fan's relations routed so far
    /// do not use, while they use another, pays the score's price of a port beyond the first
    /// (`score::fan_port_price`), so a later band of the fan leaves by the port of its trunk where that pays.
    fn fan_port_cost(&self, port_id: usize, edge: usize, outgoing: bool) -> f64 {
        if self.parameters.score.costs.signs.port.explicit <= 0.0 || self.graph.band(edge).is_none() {
            return 0.0;
        }
        let Some(fan) = self.graph.edges[edge].fan.map(|fan| &self.graph.fans[fan]) else {
            return 0.0;
        };
        let port = &self.slots.ports[port_id];
        if port.node != fan.common_node || outgoing != (fan.direction == FanDirection::Outgoing) {
            return 0.0;
        }
        let of_fan = |port: usize| self.port_uses[port].iter().any(|port_use| fan.edges.contains(&port_use.edge));
        if of_fan(port_id) || !self.slots.ports_by_node[fan.common_node].iter().flatten().any(|&other| of_fan(other)) {
            return 0.0;
        }
        crate::score::fan_port_price(self.graph, fan, &self.parameters.score)
    }

    /// A band chain through the port's node: the bands of the relation's look routed before it that continue its chain
    /// there — entering the node the relation leaves, leaving the node it enters —; the port pays what the score
    /// charges the pair with the best of them (`score::band_chain_pair`: off one level through opposite sides, a turn
    /// through adjacent ones), so a band takes the way on its chain reads best, and a branch of a fan the straightest.
    fn band_chain_cost(&self, port_id: usize, edge: usize, outgoing: bool) -> f64 {
        let costs = &self.parameters.score.costs;
        let partners = self.graph.chain_partners(edge, !outgoing);
        if partners.is_empty() || !costs.prices_band_chain() {
            return 0.0;
        }
        let port = &self.slots.ports[port_id];
        let here = crate::score::ChainEnd { edge, side: port.side, x: port.x, y: port.y, importance: self.importance(edge) };
        // The way on is read among the routed partners of the highest importance.
        let routed = partners.iter().filter(|&&partner| self.routes[partner].is_some());
        let least = routed.map(|&partner| self.importance(partner)).fold(0.0, f64::max);
        partners
            .iter()
            .filter(|&&partner| self.importance(partner) >= least)
            .filter_map(|&partner| {
                let route = self.routes[partner].as_ref()?;
                let other = &self.slots.ports[if outgoing { route.target_port } else { route.source_port }];
                let there = crate::score::ChainEnd { edge: partner, side: other.side, x: other.x, y: other.y, importance: self.importance(partner) };
                if outgoing { crate::score::band_chain_pair(self.graph, costs, &there, &here) } else { crate::score::band_chain_pair(self.graph, costs, &here, &there) }
            })
            .fold(None, |least: Option<f64>, price| Some(least.map_or(price, |least| least.min(price))))
            .unwrap_or(0.0)
    }

    /// A relation joins the bundle its mates routed before it form: a port of the shared node other than the one most
    /// of them take pays the sign `port` of a gathered bundle, a side of its own end other than the one most of them
    /// enter (leave) their ends by the sign `side` — what the score charges a relation outside the lines of its bundle.
    /// A bundle none of whose mates is routed yet leaves the relation free.
    fn off_bundle_cost(&self, port_id: usize, edge: usize, outgoing: bool) -> f64 {
        let costs = &self.parameters.score.costs;
        let Some(mates) = self.bundle_mates.get(edge).filter(|_| costs.prices_out()) else {
            return 0.0;
        };
        let port = &self.slots.ports[port_id];
        // At the source the relation leaves the shared node of its outgoing bundle and an end of its incoming one; at
        // the target, the other way round.
        let (node_mates, end_mates) = if outgoing { (&mates[0], &mates[1]) } else { (&mates[1], &mates[0]) };
        let most = |values: Vec<usize>| -> Option<usize> {
            let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
            for value in values {
                *counts.entry(value).or_default() += 1;
            }
            counts.into_iter().max_by_key(|&(value, count)| (count, std::cmp::Reverse(value))).map(|(value, _)| value)
        };
        let routed = |mates: &[usize]| -> Vec<&Route> { mates.iter().filter_map(|&mate| self.routes[mate].as_ref()).collect() };
        let node_port = most(routed(node_mates).iter().map(|route| if outgoing { route.source_port } else { route.target_port }).collect());
        let end_side = most(routed(end_mates).iter().map(|route| if outgoing { route.source_side } else { route.target_side }).collect());
        let mut cost = 0.0;
        if node_port.is_some_and(|node_port| !crate::routing::bundles::one_port(self.graph, &self.slots.ports, node_port, port_id)) {
            cost += costs.signs.port.gathered;
        }
        // The score charges a relation one sign of its bundle: `side` only to one that takes the bundle's port. At its
        // far end the router does not know the port it takes at the shared node, so it charges no `side` there: a
        // line that leaves the bundle's port for a shorter way is not charged twice.
        let _ = (end_side, port);
        cost
    }

    /// Ports of one side stand in the order of the directions their lines go to: a line from this port whose other
    /// end lies beyond a used port of the side, while a line of that port heads beyond this one, would cross it by the
    /// node. With one port a side there is no other port. `by_routes` — a routed line heads to its far port, not the
    /// middle of its far node, and a line heading beyond its port crosses it as soon as it does not head that way
    /// itself: a line straight across, or one turning back toward this port, leaves no way past it.
    fn crosses_by_the_node(&self, port_id: usize, edge: usize, outgoing: bool, by_routes: bool) -> bool {
        let slots = &self.slots;
        let port = &slots.ports[port_id];
        let along_x = side_axis(port.side) == Axis::Down;
        let at = |x: i32, y: i32| if along_x { x } else { y } as f64;
        // The middle of the node at the other end of a relation, along the side.
        let far = |edge: usize, outgoing: bool| {
            let data = &self.graph.edges[edge];
            let node_box = slots.node_boxes[if outgoing { data.target } else { data.source }];
            if along_x { (node_box.x0 + node_box.x1) / 2.0 } else { (node_box.y0 + node_box.y1) / 2.0 }
        };
        // Where a routed line ends along the side: its far port.
        let far_port = |edge: usize, outgoing: bool| {
            let route = self.routes.get(edge)?.as_ref()?;
            let far = &slots.ports[if outgoing { route.target_port } else { route.source_port }];
            Some(at(far.x, far.y))
        };
        let (here, heads) = (at(port.x, port.y), far(edge, outgoing));
        slots.ports_by_node[port.node][port.side].iter().filter(|&&other| other != port_id).any(|&other| {
            let there = at(slots.ports[other].x, slots.ports[other].y);
            self.port_uses[other].iter().any(|port_use| {
                if by_routes && let Some(back) = far_port(port_use.edge, port_use.outgoing) {
                    return (here < there && heads > there && back <= there) || (here > there && heads < there && back >= there);
                }
                let back = far(port_use.edge, port_use.outgoing);
                (here < there && heads > there && back < here) || (here > there && heads < there && back > here)
            })
        })
    }

    /// Port is available: its straight piece is free of foreign routes and foreign straight pieces.
    pub(crate) fn port_is_open(&self, port_id: usize) -> bool {
        let port = &self.slots.ports[port_id];
        let along = side_axis(port.side) as usize;
        for &crossing in &port.stub {
            let stub_port = self.occupancy.stub_port[crossing];
            if stub_port != 0 && stub_port != port_id as u32 + 1 {
                return false;
            }
            // The stub runs in the room of the lanes of another port: its end would touch theirs.
            let lanes = self.lane_room[along].get(crossing).copied().unwrap_or(0);
            if lanes != 0 && lanes != port_id as u32 + 1 {
                return false;
            }
            let occupied = self.foreign_route_at(crossing, 0);
            // A route that itself uses this port may pass through the straight piece.
            if occupied && self.port_uses[port_id].is_empty() {
                return false;
            }
        }
        true
    }

    /// The straight piece of a port runs along the zone of a band of another group, so
    /// a line of `group` could take no step of it.
    pub(crate) fn port_in_foreign_zone(&self, port_id: usize, group: u32) -> bool {
        if !self.has_bands() {
            return false;
        }
        let port = &self.slots.ports[port_id];
        let horizontal = side_axis(port.side) == Axis::Right;
        let piece: Vec<usize> = std::iter::once(port.crossing).chain(port.stub.iter().copied()).collect();
        piece.windows(2).any(|pair| {
            self.in_foreign_zone(pair[0], Some(horizontal), group) && self.in_foreign_zone(pair[1], Some(horizontal), group)
        })
    }

    /// Port is available to a trunk group (`DiagramGraph::trunk_group`): its straight piece holds no foreign route
    /// and no straight piece of a port that relations of another trunk use.
    pub(crate) fn port_is_open_to(&self, port_id: usize, group: u32) -> bool {
        self.slots.ports[port_id].stub.iter().all(|&crossing| {
            let stub_port = self.occupancy.stub_port[crossing];
            // The straight piece of a port across the corridor may end in the same crossing: the fan's own port.
            let own_port = stub_port != 0
                && self.port_uses[stub_port as usize - 1].iter().all(|port_use| self.graph.trunk_of(port_use.group) == group);
            let occupancy = &self.occupancy;
            let foreign = [occupancy.straight[0][crossing], occupancy.straight[1][crossing], occupancy.turning[crossing]]
                .iter()
                .any(|&owner| owner != 0 && self.graph.trunk_of(owner) != group);
            (stub_port == 0 || stub_port == port_id as u32 + 1 || own_port) && !foreign
        })
    }

    /// Foreign route at a crossing.
    /// Whether a crossing lies on the straight piece of a free port — one no route uses yet — of a node a band does not
    /// end at: the band's zone there closes that port to the lines laid after it.
    pub(crate) fn on_free_port_piece(&self, route: &RouteContext, crossing: usize) -> bool {
        let port = self.slots.port_pieces.get(crossing).copied().unwrap_or(0);
        if route.reach == 0 || port == 0 || self.occupancy.stub_port[crossing] != 0 {
            return false;
        }
        let node = self.slots.ports[port as usize - 1].node;
        node != self.slots.ports[route.source_port].node && node != self.slots.ports[route.target_port].node
    }

    pub(crate) fn foreign_route_at(&self, crossing: usize, group: u32) -> bool {
        let occupancy = &self.occupancy;
        [occupancy.straight[0][crossing], occupancy.straight[1][crossing], occupancy.turning[crossing]]
        .iter()
        .any(|&owner| owner != 0 && owner != group)
    }

    /// Fan block in one operation: trunk from the shared node to the spine, spine along the targets, branches into
    /// target ports on side facing_side. find_trunk finds the trunk over hubs. Success — all fan
    /// relations occupy the slot layout; failure — nothing is occupied.
    pub fn route_fan_block(
        &mut self,
        fan: usize,
        facing_side: Side,
        spine_offset: i32,
        node_width: i32,
        node_height: i32,
        find_trunk: &dyn Fn(&Router, &TrunkGoal) -> Option<(usize, Vec<usize>)>,
    ) -> bool {
        let graph = self.graph;
        let fan_data = &graph.fans[fan];
        let outgoing = fan_data.direction == crate::graph::FanDirection::Outgoing;
        let edge_of_member: HashMap<usize, usize> = fan_data
            .edges
            .iter()
            .map(|&edge| {
                (
                    if outgoing {
                        graph.edges[edge].target
                    } else {
                        graph.edges[edge].source
                    },
                    edge,
                )
            })
            .collect();
        let side_length = if side_axis(facing_side) == Axis::Down { node_width } else { node_height };
        // Each target's port on side facing_side: the middle of the side; for a fan of bands, the open one nearest to
        // it when a band of another fan of the member holds the middle.
        let bands = fan_data.edges.iter().any(|&edge| graph.band(edge).is_some());
        let mut member_ports: Vec<(usize, (i32, i32), usize)> = Vec::new();
        for &member in &fan_data.members {
            let ports = &self.slots.ports_by_node[member][facing_side];
            let off_middle = |port: usize| (self.slots.ports[port].offset * 2 - side_length).abs();
            let chosen = match ports.iter().copied().find(|&port| off_middle(port) == 0) {
                Some(middle) if bands && !self.port_is_open(middle) => ports
                    .iter()
                    .copied()
                    .filter(|&port| self.port_is_open(port))
                    .min_by_key(|&port| (off_middle(port), port))
                    .or(Some(middle)),
                Some(middle) => Some(middle),
                None => ports.first().copied(),
            };
            match chosen {
                Some(port) if self.port_is_open(port) => {
                    let port_data = &self.slots.ports[port];
                    member_ports.push((port, (port_data.x, port_data.y), port_data.node));
                }
                _ => return false,
            }
        }
        // The spine keeps its offset from the target that reaches furthest toward it: in a row of targets of
        // several heights, entered from below, it runs under the slots of the tallest one, in the corridor the
        // plan of the block widened; with targets of one slot every port lies on one line anyway.
        let horizontal = side_axis(facing_side) == Axis::Right;
        let across = |(x, y): (i32, i32)| if horizontal { x } else { y };
        let step = side_step(facing_side);
        let reach_of = |&(_, point, member): &(usize, (i32, i32), usize)| {
            let span = graph.span_of(member);
            if facing_side == DOWN && span > 1 {
                // Under the last of its rows its box reaches, as the hub graph takes its rows (`HubGraph::build`).
                let rect = self.slots.node_boxes[member];
                let top_row = self.slots.row_of(rect.y0 as i32);
                let last = (top_row..top_row + span as usize).rev().find(|&row| f64::from(self.slots.row_starts[row]) < rect.y1).unwrap_or(top_row);
                self.slots.row_starts[last] + node_height
            } else {
                across(point)
            }
        };
        let reaches = member_ports.iter().map(reach_of);
        let reach = if step > 0 { reaches.max() } else { reaches.min() }.expect("there are targets");
        let spine_line = reach + step * spine_offset;
        let spine: Vec<(i32, i32)> = member_ports
            .iter()
            .map(|&(_, (x, y), _)| if horizontal { (spine_line, y) } else { (x, spine_line) })
            .collect();
        let x0 = spine.iter().map(|point| point.0).min().expect("there are targets");
        let x1 = spine.iter().map(|point| point.0).max().expect("there are targets");
        let y0 = spine.iter().map(|point| point.1).min().expect("there are targets");
        let y1 = spine.iter().map(|point| point.1).max().expect("there are targets");
        let width_rails = self.slots.width;
        if x0 < 0 || y0 < 0 || x1 >= width_rails as i32 || y1 >= self.slots.height as i32 {
            return false;
        }
        let vertical_spine = x0 == x1;
        let least = self.parameters.trunk_meeting;
        // The trunk meets the spine on a branch's level or `trunk_meeting` from every branch at least: nearer, a piece
        // is too short, or the branch beyond the meeting jogs to the trunk.
        let meeting_point_allowed = |crossing: usize| {
            let (x, y) = self.slots.crossing_position(crossing);
            spine.iter().all(|&(spine_x, spine_y)| {
                let distance = if vertical_spine {
                    (y - spine_y).abs()
                } else {
                    (x - spine_x).abs()
                };
                distance == 0 || distance >= least
            })
        };
        let found = find_trunk(
            self,
            &TrunkGoal {
                edge: fan_data.edges[0],
                common_node: fan_data.common_node,
                outgoing,
                x0,
                y0,
                x1,
                y1,
                allowed: &meeting_point_allowed,
            },
        );
        let Some((trunk_port, trunk)) = found else {
            return false;
        };
        let meeting = *trunk.last().expect("trunk is not empty");
        let meeting_point = self.slots.crossing_position(meeting);
        let mut made = Vec::new();
        for (index, &(port_id, port_point, member)) in member_ports.iter().enumerate() {
            let mut crossings = trunk.clone();
            crossings.extend(straight_line_crossings(
                meeting_point,
                spine[index],
                width_rails,
            ));
            crossings.extend(straight_line_crossings(
                spine[index],
                port_point,
                width_rails,
            ));
            crossings.dedup();
            let edge = edge_of_member[&member];
            let route = if outgoing {
                self.make_route(edge, trunk_port, port_id, crossings)
            } else {
                crossings.reverse();
                self.make_route(edge, port_id, trunk_port, crossings)
            };
            let legal = self
                .adopt(&route)
                .filter(|adopted| self.compatible(adopted) && self.runs_long_enough(adopted));
            let Some(legal) = legal else {
                for &edge in &made {
                    self.release(edge);
                }
                return false;
            };
            made.push(legal.edge);
            self.commit(legal);
        }
        true
    }

    /// Forks on neighbouring rails: relations of one port run a shared segment, one turns off it, and the other
    /// goes on and turns in the same slot. The same at a shared entry, counting from the target port.
    pub fn offset_forks(&self) -> Vec<OffsetFork> {
        let routes: Vec<&Route> = self.routes.iter().flatten().collect();
        let mut splits = Vec::new();
        for (index, first) in routes.iter().enumerate() {
            for second in &routes[index + 1..] {
                if first.source_port == second.source_port
                    && let Some(split) = self.offset_fork(first, second, true)
                {
                    splits.push(split);
                }
                if first.target_port == second.target_port
                    && let Some(split) = self.offset_fork(first, second, false)
                {
                    splits.push(split);
                }
            }
        }
        splits
    }

    /// Pairs of relations with a fork on neighbouring rails.
    pub fn misaligned_forks(&self) -> Vec<(usize, usize)> {
        self.offset_forks()
            .iter()
            .map(|split| (split.straight_edge, split.turning_edge))
            .collect()
    }

    /// Fork of two paths from a shared port (from_source) or into a shared port: the one going straight turns
    /// in the same slot as the fork.
    fn offset_fork(
        &self,
        first: &Route,
        second: &Route,
        from_source: bool,
    ) -> Option<OffsetFork> {
        // The crossing `index` of a route counted from the shared port.
        let at = |route: &Route, index: usize| {
            if from_source { route.crossings[index] } else { route.crossings[route.crossings.len() - 1 - index] }
        };
        let lengths = [first.crossings.len(), second.crossings.len()];
        let common = (0..lengths[0].min(lengths[1])).take_while(|&index| at(first, index) == at(second, index)).count();
        if common < 2 || common >= lengths[0] || common >= lengths[1] {
            return None;
        }
        let fork = at(first, common - 1);
        let step = fork as i64 - at(first, common - 2) as i64;
        let (fork_x, fork_y) = self.slots.crossing_position(fork);
        for (straight, path) in [first, second].into_iter().enumerate() {
            if at(path, common) as i64 - fork as i64 != step {
                continue;
            }
            let mut last = common;
            while last + 1 < lengths[straight] && at(path, last + 1) as i64 - at(path, last) as i64 == step {
                last += 1;
            }
            if last + 1 >= lengths[straight] {
                continue;
            }
            let (bend_x, bend_y) = self.slots.crossing_position(at(path, last));
            let same_slot = if step.abs() == 1 {
                self.slots.column_of(bend_x) == self.slots.column_of(fork_x)
            } else {
                self.slots.row_of(bend_y) == self.slots.row_of(fork_y)
            };
            if same_slot {
                let edges = [first.edge, second.edge];
                return Some(OffsetFork {
                    straight_edge: edges[straight],
                    turning_edge: edges[1 - straight],
                    fork: (fork_x, fork_y),
                    bend: (bend_x, bend_y),
                    from_source,
                });
            }
        }
        None
    }

    /// Moves route bend `at` onto line `through` together with the cross segment: the segment after the bend
    /// (towards the target) when from_source, before the bend otherwise. Success — the route is valid and occupied; failure — the old
    /// route stays in place.
    pub fn slide_bend(
        &mut self,
        edge: usize,
        at: (i32, i32),
        through: (i32, i32),
        from_source: bool,
    ) -> bool {
        let Some(old) = self.routes[edge].clone() else {
            return false;
        };
        let mut points = old.points.clone();
        let Some(index) = points.iter().position(|&point| point == at) else {
            return false;
        };
        let partner = if from_source {
            index + 1
        } else {
            index.wrapping_sub(1)
        };
        // Route ends are ports: they do not move.
        if index == 0 || index + 1 >= points.len() || partner == 0 || partner + 1 >= points.len() {
            return false;
        }
        let along_x = at.1 == through.1;
        for moved in [index, partner] {
            if along_x {
                points[moved].0 = through.0;
            } else {
                points[moved].1 = through.1;
            }
        }
        // Neighbouring segments do not vanish or change direction.
        let keeps_direction = |a: usize, b: usize| {
            let before = (
                (old.points[b].0 - old.points[a].0).signum(),
                (old.points[b].1 - old.points[a].1).signum(),
            );
            let after = (
                (points[b].0 - points[a].0).signum(),
                (points[b].1 - points[a].1).signum(),
            );
            after != (0, 0) && after == before
        };
        let (low, high) = (index.min(partner), index.max(partner));
        if !keeps_direction(low - 1, low) || !keeps_direction(high, high + 1) {
            return false;
        }
        let crossings = polyline_crossings(&points, self.slots.width);
        let route = Route {
            bends: points.len() - 2,
            length: crossings.len() - 1,
            crossings,
            points,
            ..old.clone()
        };
        // Check before release: the relation's own old route is its own group and does not interfere; a failure is handled
        // without rebuilding occupancy. A band's old pieces would stand beside its moved ones: it is checked released.
        let valid = |router: &Router, route: &Route| {
            router
                .adopt(route)
                .filter(|route| router.compatible(route) && router.runs_long_enough(route))
        };
        if self.band(edge).is_none() && valid(self, &route).is_none() {
            return false;
        }
        self.release(edge);
        match self
            .adopt(&route)
            .filter(|route| self.compatible(route) && self.runs_long_enough(route))
        {
            Some(route) => {
                self.commit(route);
                true
            }
            None => {
                self.commit(old);
                false
            }
        }
    }

    /// Route segments obey the rules: inner ones at least min_run, end ones the straight port piece.
    /// The last piece of a band holds its whole head.
    pub(crate) fn runs_long_enough(&self, route: &Route) -> bool {
        let points = &route.points;
        let head = self.band(route.edge).map_or(0, |band| band.head);
        let length = |index: usize| (points[index + 1].0 - points[index].0).abs() + (points[index + 1].1 - points[index].1).abs();
        if points.len() <= 2 {
            // A single piece is both branches of its relation.
            let rooms = self.parameters.branch_rooms.get(route.edge).map_or(0, |rooms| rooms[0].max(rooms[1]));
            let shortest = head.max(rooms);
            return shortest == 0 || points.len() < 2 || length(0) >= shortest;
        }
        let (source_piece, target_piece) = (self.end_piece(route.edge, false), self.end_piece(route.edge, true));
        (0..points.len() - 1).all(|index| {
            let shortest = if index == 0 {
                source_piece
            } else if index == points.len() - 2 {
                target_piece
            } else {
                self.parameters.min_run
            };
            let shortest = if index == points.len() - 2 { shortest.max(head) } else { shortest };
            length(index) >= shortest
        })
    }

    pub(crate) fn make_route(
        &self,
        edge: usize,
        source_port: usize,
        target_port: usize,
        crossings: Vec<usize>,
    ) -> Route {
        let slots = &self.slots;
        let positions: Vec<(i32, i32)> = crossings
            .iter()
            .map(|&crossing| slots.crossing_position(crossing))
            .collect();
        let mut points = vec![positions[0]];
        for index in 1..positions.len().saturating_sub(1) {
            let (ax, ay) = positions[index - 1];
            let (bx, by) = positions[index];
            let (cx, cy) = positions[index + 1];
            if (bx - ax) * (cy - by) - (by - ay) * (cx - bx) != 0 {
                points.push(positions[index]);
            }
        }
        points.push(*positions.last().expect("route is not empty"));
        let source = &slots.ports[source_port];
        let target = &slots.ports[target_port];
        Route {
            edge,
            group: self.line_group(edge),
            source_port,
            target_port,
            source_port_key: (source.node, source.side, source.offset),
            target_port_key: (target.node, target.side, target.offset),
            source_side: source.side,
            target_side: target.side,
            bends: points.len() - 2,
            length: crossings.len() - 1,
            crossings,
            points,
        }
    }

    /// Occupies the slot layout with a route.
    pub fn commit(&mut self, route: Route) {
        self.occupy(&route);
        let edge = route.edge;
        let ports = [route.source_port, route.target_port];
        let previous = self.routes[edge].replace(route);
        let before = previous.as_ref().map(|previous| [previous.source_port, previous.target_port]);
        if let Some(journal) = &mut self.journal {
            journal.push(Undo::Route(edge, previous));
        }
        // The lanes of its ports are laid again with it among them: as `compatible` laid them for it, when it did so on
        // this occupancy.
        if self.parameters.lanes.is_some() {
            let cached = std::mem::take(&mut *self.lane_cache.borrow_mut());
            let edge_now = self.routes[edge].as_ref().expect("committed");
            let mut laid: Vec<(usize, LaidLanes)> = cached
                .into_iter()
                .filter(|(changes, _, cached_edge, crossings, _)| *changes == self.changes && *cached_edge == edge && *crossings == edge_now.crossings)
                .map(|(_, port, _, _, lanes)| (port, lanes))
                .collect();
            for port in ports.into_iter().chain(before.into_iter().flatten()) {
                match laid.iter().position(|(cached_port, _)| *cached_port == port) {
                    Some(index) => {
                        let (_, lanes) = laid.swap_remove(index);
                        self.put_lanes(port, Some(lanes));
                    }
                    None => self.relay_lanes(port),
                }
            }
            // The bands its chain runs on in: their ports stand their lanes about a band that holds the chain's level
            // (`holds_chain_level`), which this band may complete.
            let graph = self.graph;
            if !graph.band_chains.is_empty() && graph.band(edge).is_some() {
                let partners: BTreeSet<usize> = graph.chain_partners(edge, false).iter().chain(graph.chain_partners(edge, true)).copied().collect();
                let ports: BTreeSet<usize> = partners
                    .into_iter()
                    .filter_map(|partner| self.routes[partner].as_ref().map(|route| [route.source_port, route.target_port]))
                    .flatten()
                    .filter(|port| self.lanes.contains_key(port))
                    .collect();
                for port in ports {
                    self.relay_lanes(port);
                }
            }
        }
        self.changes += 1;
    }

    /// Release rebuilds occupancy: a shared segment may have several owners.
    pub fn release(&mut self, edge: usize) {
        debug_assert!(self.journal.is_none(), "a release rebuilds the occupancy the journal records");
        if self.routes[edge].take().is_none() {
            return;
        }
        self.rebuild();
    }

    /// The lanes of every port as laid now: with the routes of this moment, the state `relay` lays moved routes over.
    pub fn lane_snapshot(&self) -> LaneSnapshot {
        LaneSnapshot(self.lanes.clone())
    }

    /// Lays `moved` in place of the routes of their relations over a saved state — the routes `saved` and their lanes
    /// `lanes` —, with one rebuild of the occupancy: the other routes of that state as they are, the lanes of a port no
    /// moved route leaves or enters, now or there, as laid there; then each moved route where it obeys the rules of a
    /// laid route (`adopt`, `compatible`, the lengths of its pieces). Returns the relations whose moved route does
    /// not, each with the ends at fault — at its source and at its target: those whose lanes find no free room, else
    /// both —; they are left unrouted, for the caller to lay again. With nothing moved, the saved state comes back.
    pub fn relay(&mut self, moved: Vec<Route>, saved: &[Option<Route>], lanes: &LaneSnapshot) -> Vec<(usize, [bool; 2])> {
        debug_assert!(self.journal.is_none(), "a relay rebuilds the occupancy the journal records");
        self.routes.clone_from_slice(saved);
        let mut touched: BTreeSet<usize> = BTreeSet::new();
        for route in &moved {
            touched.extend([route.source_port, route.target_port]);
            if let Some(old) = self.routes[route.edge].take() {
                touched.extend([old.source_port, old.target_port]);
            }
        }
        let kept: BTreeMap<usize, LaidLanes> = lanes.0.iter().filter(|(port, _)| !touched.contains(port)).map(|(&port, laid)| (port, laid.clone())).collect();
        self.rebuild_keeping(kept);
        let mut failed = Vec::new();
        for route in moved {
            match self.adopt(&route) {
                Some(route) if self.compatible(&route) && self.runs_long_enough(&route) => self.commit(route),
                adopted => {
                    let blame = adopted.map(|route| [route.source_port, route.target_port].map(|port| self.lanes_refuse(&route, port)));
                    failed.push((route.edge, blame.filter(|blame| blame[0] || blame[1]).unwrap_or([true, true])));
                }
            }
        }
        failed
    }

    /// The relation `edge` laid anew between two given ports with at most `most_bends` bends, as the routing prices a
    /// path on the rails: out along the straight piece of the source port, the cheapest path of no more bends by the
    /// price of its length, its bends and what it passes (`step_allowed`, `crossing_cost`), in along the straight piece
    /// of the target port; the occupancy as it stands, the route itself not laid. The search runs toward the target:
    /// a path that cannot come in with the bends it has left is dropped, and the paths are taken by their price plus
    /// the least the rest can cost. None when no such path joins them or the route breaks a rule of a laid route.
    pub(crate) fn route_between(&self, edge: usize, source_port: usize, target_port: usize, most_bends: usize) -> Option<Route> {
        let slots = &self.slots;
        let (source, target) = (&slots.ports[source_port], &slots.ports[target_port]);
        let context = RouteContext {
            edge,
            group: self.line_group(edge),
            source_port,
            target_port,
            importance: self.importance(edge),
            reach: self.band(edge).map_or(0, |band| band.reach),
        };
        let costs = &self.parameters.score.costs;
        let (width, height) = (slots.width as i32, slots.height as i32);
        let start: Vec<usize> = std::iter::once(source.crossing).chain(source.stub.iter().copied()).collect();
        let finish: Vec<usize> = target.stub.iter().rev().copied().chain(std::iter::once(target.crossing)).collect();
        // The path runs from the outer end of the source's straight piece to the outer end of the target's, and turns in
        // there.
        let (first, last) = (*start.last()?, finish[0]);
        let inner = *finish.get(1)?;
        let step = |crossing: usize, direction: usize| {
            let (x, y) = slots.crossing_position(crossing);
            let (x, y) = (x + STEP_X[direction], y + STEP_Y[direction]);
            (x >= 0 && y >= 0 && x < width && y < height).then(|| slots.crossing_at(x, y))
        };
        // Prices in thousandths, so the heap orders whole numbers.
        let price = |value: f64| (value * 1000.0).round() as i64;
        let came = |from: usize, to: usize| (0..4).find(|&direction| step(from, direction) == Some(to)).expect("neighbouring crossings");
        // The fewest bends a path at a crossing, going one way, still takes to come into the target's straight piece
        // along it, by where the piece's outer end lies ahead of the path and beside it: none on its line ahead; one
        // across its line toward it with the end ahead; two going its way or back with the end off its line; else more.
        let (goal_x, goal_y) = slots.crossing_position(last);
        let into = came(last, inner);
        let fewest_bends = |crossing: usize, way: usize| -> usize {
            let (x, y) = slots.crossing_position(crossing);
            let (dx, dy) = (goal_x - x, goal_y - y);
            let ahead = dx * STEP_X[into] + dy * STEP_Y[into];
            let beside = dy * STEP_X[into] - dx * STEP_Y[into];
            if way == into {
                if ahead < 0 { 4 } else if beside == 0 { 0 } else { 2 }
            } else if way == (into + 2) % 4 {
                if beside == 0 { 4 } else { 2 }
            } else {
                let toward = STEP_Y[way] * STEP_X[into] - STEP_X[way] * STEP_Y[into];
                if beside * toward >= 0 && ahead >= 0 { 1 } else { 3 }
            }
        };
        // The least the rest of a path costs: a step a rail to the outer end and one in, and the bends it still takes.
        let (step_price, bend_price) = (price(costs.length), price(costs.bend + costs.length) - price(costs.length));
        let least = |crossing: usize, bends: usize| {
            let (x, y) = slots.crossing_position(crossing);
            i64::from((goal_x - x).abs() + (goal_y - y).abs() + 1) * step_price + bends as i64 * bend_price
        };
        // A* over a crossing, the way the path came into it and the bends it took.
        let layers = most_bends + 1;
        let state_of = |crossing: usize, way: usize, bends: usize| (crossing * 4 + way) * layers + bends;
        // Read and written by state, never walked: the fixed hasher, not SipHash.
        let mut best: HashMap<usize, (i64, usize)> = HashMap::default();
        let mut heap = std::collections::BinaryHeap::new();
        let way = came(start[start.len() - 2], first);
        if fewest_bends(first, way) > most_bends {
            return None;
        }
        let origin = state_of(first, way, 0);
        best.insert(origin, (0, origin));
        heap.push(std::cmp::Reverse((least(first, fewest_bends(first, way)), 0_i64, origin)));
        let mut goal = None;
        while let Some(std::cmp::Reverse((_, cost, state))) = heap.pop() {
            if cost > best[&state].0 {
                continue;
            }
            let (crossing, way, bends) = (state / layers / 4, state / layers % 4, state % layers);
            let previous = step(crossing, (way + 2) % 4).expect("the crossing it came from");
            if crossing == inner && previous == last {
                goal = Some(state);
                break;
            }
            for direction in 0..4 {
                if direction == (way + 2) % 4 {
                    continue;
                }
                let Some(next) = step(crossing, direction) else { continue };
                let entering = crossing == last && next == inner;
                if !entering && (finish[1..].contains(&next) || start.contains(&next)) || !self.step_allowed(&context, crossing, next) {
                    continue;
                }
                let next_bends = bends + usize::from(direction != way);
                let left = if entering { 0 } else { fewest_bends(next, direction) };
                if next_bends + left > most_bends {
                    continue;
                }
                let Some(passing) = self.crossing_cost(&context, previous, crossing, next) else { continue };
                let bend = if direction == way { 0.0 } else { costs.bend };
                let next_state = state_of(next, direction, next_bends);
                let next_cost = cost + price(passing + bend + costs.length);
                if best.get(&next_state).is_none_or(|&(known, _)| next_cost < known) {
                    best.insert(next_state, (next_cost, state));
                    let rest = if entering { 0 } else { least(next, left) };
                    heap.push(std::cmp::Reverse((next_cost + rest, next_cost, next_state)));
                }
            }
        }
        let mut path = Vec::new();
        let mut state = goal?;
        while state != origin {
            path.push(state / layers / 4);
            state = best[&state].1;
        }
        path.reverse();
        let crossings: Vec<usize> = start.iter().copied().chain(path).chain(finish.iter().skip(2).copied()).collect();
        let route = self.make_route(edge, source_port, target_port, crossings);
        self.adopt(&route).filter(|route| self.compatible(route) && self.runs_long_enough(route) && route.bends <= most_bends)
    }

    /// The arrow price of the score for `edge` entering at `port_id`: the entry side fixes the last segment, so the line
    /// enters against the side's outward direction. As in the score, the boxes stand level by the rows they cover, and
    /// a relation of a flow of one axis reads both in the frame of the flow.
    pub(crate) fn entry_arrow(&self, port_id: usize, edge: usize) -> f64 {
        let port = &self.slots.ports[port_id];
        let graph_edge = &self.graph.edges[edge];
        let (source_box, target_box) = (self.slots.node_boxes[graph_edge.source], self.slots.node_boxes[graph_edge.target]);
        let along_x = (target_box.x0 + target_box.x1) - (source_box.x0 + source_box.x1);
        let rows = |node_box: &crate::pixels::Rect| (self.slots.row_of(node_box.y0 as i32) as i32, self.slots.row_of(node_box.y1 as i32) as i32);
        let level = crate::graph::level(rows(&source_box), rows(&target_box));
        let along_y = if level { 0.0 } else { (target_box.y0 + target_box.y1) - (source_box.y0 + source_box.y1) };
        let frame = self.graph.edge_frame[edge];
        let arrow = frame.turn(-STEP_X[port.side], -STEP_Y[port.side]);
        self.parameters.score.arrow(arrow, frame.turn(along_x, along_y)) * self.importance(edge)
    }

    /// Whether an end of `edge` at `port` — leaving it or entering — would touch the end of another relation at another
    /// port of its side: nearer than their reach and the gap (`RouterParameters::head_room`; false when that is off), on a
    /// side whose straight part cannot hold its ends spread apart in pixels (`spread_holds`); `straight` — the line of
    /// the end runs straight to its other end, as far as it is known.
    pub(crate) fn touches_beside(&self, port_id: usize, edge: usize, leaves: bool, straight: bool) -> bool {
        if !self.parameters.head_room {
            return false;
        }
        let port = &self.slots.ports[port_id];
        let own = self.parameters.end_reach[edge][usize::from(!leaves)] + self.parameters.band_head_gap / 2.0;
        let near = self.side_ports(port_id).any(|other| {
            let beside = &self.slots.ports[other];
            let ends = self.port_uses[other].iter().filter(|other_use| other_use.edge != edge).map(|other_use| (other_use.edge, other_use.outgoing));
            if other == port_id || ends.clone().next().is_none() {
                return false;
            }
            let (before, after) = self.drawn_extent(other, ends);
            let apart = f64::from(port.offset - beside.offset);
            apart.abs() < own + if apart > 0.0 { after } else { before } - EPSILON
        });
        near && !self.spread_holds(port_id, edge, leaves, straight)
    }

    /// The ports of the side of `port`, those opened for the port plan among them.
    fn side_ports(&self, port: usize) -> impl Iterator<Item = usize> + '_ {
        self.ports_of(self.slots.ports[port].node, self.slots.ports[port].side)
    }

    /// The ports of a side of a node, those opened for the port plan among them.
    fn ports_of(&self, node: usize, side: Side) -> impl Iterator<Item = usize> + '_ {
        let opened = self.slots.opened.iter().copied().filter(move |&other| (self.slots.ports[other].node, self.slots.ports[other].side) == (node, side));
        self.slots.ports_by_node[node][side].iter().copied().chain(opened)
    }

    /// Whether the side of `port`, with an end of `edge` there — of a straight line when `straight` —, holds its ends
    /// apart as the picture spreads a side whose ends stand nearer than they need (`finish::group_places`), in rails:
    /// the ends at each port in use one group, the groups in the order of their ports, a spacing apart — the most two
    /// neighbours need, their reach and the gap —, symmetric about the middle port, the body of each a rail at least off
    /// the box's corners. A group the picture may hold where it stands (`held_in_picture`) sets where the spread
    /// stands; with two such groups, with no middle port, and on the left and the right side of a tall node, which the
    /// picture does not spread, the rails decide.
    fn spread_holds(&self, port: usize, edge: usize, leaves: bool, straight: bool) -> bool {
        let (node, side) = (self.slots.ports[port].node, self.slots.ports[port].side);
        if side_axis(side) == Axis::Right && self.graph.span_of(node) > 1 {
            return false;
        }
        // The groups by port, in the order of their offsets: the port, its offset, its ends and whether it is held.
        let mut groups: Vec<(usize, i32, Vec<(usize, bool)>, bool)> = Vec::new();
        let mut middle = None;
        for other in self.side_ports(port) {
            let offset = self.slots.ports[other].offset;
            if !self.slots.ports[other].extra {
                middle.get_or_insert(offset);
            }
            let mut ends: Vec<(usize, bool)> = self.port_uses[other].iter().filter(|other_use| other_use.edge != edge).map(|other_use| (other_use.edge, other_use.outgoing)).collect();
            let mut held = ends.iter().any(|&(other_edge, _)| self.held_in_picture(other, other_edge, self.routes[other_edge].as_ref().is_some_and(|route| route.points.len() == 2)));
            if other == port {
                ends.push((edge, leaves));
                held |= self.held_in_picture(port, edge, straight);
            }
            if !ends.is_empty() && !groups.iter().any(|&(at, _, _, _)| at == other) {
                groups.push((other, offset, ends, held));
            }
        }
        let Some(middle) = middle else { return false };
        groups.sort_by_key(|&(_, offset, _, _)| offset);
        let extents: Vec<(f64, f64)> = groups.iter().map(|(at, _, ends, _)| self.drawn_extent(*at, ends.iter().copied())).collect();
        let spacing = extents.windows(2).map(|pair| pair[0].1 + pair[1].0).fold(0.0, f64::max);
        let held: Vec<usize> = (0..groups.len()).filter(|&index| groups[index].3).collect();
        let half = (groups.len() - 1) as f64 / 2.0;
        let centre = match held[..] {
            [] => f64::from(middle),
            [index] => f64::from(groups[index].1) - (index as f64 - half) * spacing,
            _ => return false,
        };
        // A body beyond a line's stroke stands on the side; a head stands off it, its point on it.
        let body = |ends: &[(usize, bool)]| ends.iter().map(|&(edge, _)| (self.parameters.end_reach[edge][0] - self.parameters.line_reach).max(0.0)).fold(0.0, f64::max);
        let node_box = &self.slots.node_boxes[node];
        let length = if side_axis(side) == Axis::Down { node_box.x1 - node_box.x0 } else { node_box.y1 - node_box.y0 };
        centre - half * spacing - body(&groups[0].2) >= crate::sizes::LINE_GAP_RAILS - EPSILON
            && centre + half * spacing + body(&groups[groups.len() - 1].2) <= length - crate::sizes::LINE_GAP_RAILS + EPSILON
    }

    /// Whether the picture may hold the end of `edge` at `port` where it stands when it spreads the side: the end of a
    /// straight line — its far end may not follow —, an end a lane of its far port carries (`far_lane_shift`), and a band whose run goes on through the node: a band of its look
    /// (`LineKey`) ends on the opposite side of the node level with it (`finish::level_through`).
    fn held_in_picture(&self, port: usize, edge: usize, straight: bool) -> bool {
        if straight {
            return true;
        }
        // An end a lane of its far port carries stands where that lane puts it: the picture does not move it.
        let leaves = self.routes[edge].as_ref().is_some_and(|route| route.source_port == port);
        if self.far_lane_shift(edge, leaves, self.slots.ports[port].side).abs() > EPSILON {
            return true;
        }
        if self.graph.band(edge).is_none() {
            return false;
        }
        let here = &self.slots.ports[port];
        let key = self.graph.line_keys.get(edge);
        self.ports_of(here.node, OPPOSITE_SIDE[here.side]).filter(|&other| self.slots.ports[other].offset == here.offset).any(|other| {
            self.port_uses[other].iter().any(|other_use| other_use.edge != edge && self.graph.band(other_use.edge).is_some() && self.graph.line_keys.get(other_use.edge) == key)
        })
    }

    /// How far the ends `ends` at `port` reach before and after the port along its side, the gap to a neighbour's end
    /// in half, rails: each end's reach across the side (`RouterParameters::end_reach`) about the place of its lane.
    pub(crate) fn end_extent(&self, port: usize, ends: impl IntoIterator<Item = (usize, bool)>) -> (f64, f64) {
        self.extent_with(port, self.lanes.get(&port), ends, false)
    }

    /// `end_extent` with each end where the picture draws it: an end with no lane at its port stands where a lane of its
    /// far port puts it (`far_lane_shift`). The measure of whether an end touches the ends beside it as the picture
    /// spreads the side (`touches_beside`, `spread_holds`) and of where a lane brings a far end (`lay_lanes`); the port
    /// plan, which places the ends of a side and lays their routes anew, measures them at their own lanes.
    fn drawn_extent(&self, port: usize, ends: impl IntoIterator<Item = (usize, bool)>) -> (f64, f64) {
        self.extent_with(port, self.lanes.get(&port), ends, true)
    }

    /// `end_extent` with the lanes `lanes` at the port in place of those laid there; with the lanes of the far ports
    /// when `drawn` (`drawn_extent`).
    fn extent_with(&self, port: usize, lanes: Option<&LaidLanes>, ends: impl IntoIterator<Item = (usize, bool)>, drawn: bool) -> (f64, f64) {
        let laid = lanes.zip(self.parameters.lanes.as_ref());
        let hand = self.lane_hand(port);
        let half_gap = self.parameters.band_head_gap / 2.0;
        let side = self.slots.ports[port].side;
        ends.into_iter().fold((0.0_f64, 0.0_f64), |(before, after), (edge, leaves)| {
            let reach = self.parameters.end_reach[edge][usize::from(!leaves)];
            // The end's place: its lane at the port; as drawn, else the lane of its far port where that lane runs on to it.
            let place = laid
                .and_then(|(laid, lanes)| laid.ends.iter().find(|end| end.0 == edge && end.1 == leaves).map(|end| hand * end.2 / lanes.rail_pixels))
                .unwrap_or_else(|| if drawn { self.far_lane_shift(edge, leaves, side) } else { 0.0 });
            (before.max(reach - place + half_gap), after.max(reach + place + half_gap))
        })
    }

    /// How far the lane of the far port of `edge` moves its end — the source when `leaves` — along its side, rails, in
    /// the side's own direction: a lane runs on along every piece it shares with its bundle, and where it shares them
    /// all the way back, the end stands off its port by as much (`lane_shifts`).
    pub(crate) fn far_lane_shift(&self, edge: usize, leaves: bool, side: Side) -> f64 {
        let Some(route) = self.routes[edge].as_ref() else { return 0.0 };
        let Some(shifts) = self.lane_shifts(route) else { return 0.0 };
        let piece = if leaves { 0 } else { route.points.len() - 2 };
        let ((ax, ay), (bx, by)) = (route.points[piece], route.points[piece + 1]);
        // The right of a piece walked from the source: east turns south, south turns west.
        let (right_x, right_y) = (-(by - ay).signum(), (bx - ax).signum());
        shifts[piece] * f64::from(if side_axis(side) == Axis::Down { right_x } else { right_y })
    }

    /// The sign that turns the place of a lane at `port` into a place along its side: a lane's place is to the right
    /// walking out of the port — along the side, down on the right side, left on the bottom, up on the left and right on
    /// the top.
    fn lane_hand(&self, port: usize) -> f64 {
        match self.slots.ports[port].side {
            crate::slots::RIGHT | crate::slots::UP => 1.0,
            _ => -1.0,
        }
    }

    /// How far the lanes of `ends` — relations and whether they leave the port — reach along the side of `port` before
    /// and after it, rails: the farthest lane to each hand and the room the end of another line keeps from its stroke
    /// (`LaneParameters::ends`), counted as a band's reach is. None when no lanes stand at the port.
    /// `lane_reach` with the lanes of the port standing about the lane of `about` — a band that holds its chain's level,
    /// as `lay_lanes` stands them once the chain is level (`holds_chain_level`).
    pub(crate) fn lane_reach_about(&self, port: usize, ends: &[(usize, bool)], about: (usize, bool)) -> Option<(i32, i32)> {
        let (laid, lanes) = (self.lanes.get(&port)?, self.parameters.lanes.as_ref()?);
        let hand = self.lane_hand(port);
        let reach = |pixels: f64| (((pixels + lanes.ends) / lanes.rail_pixels).ceil() as i32 - 1).max(0);
        let centre = laid.ends.iter().find(|(edge, leaves, _, _)| (*edge, *leaves) == about).map(|&(_, _, place, _)| hand * place)?;
        // Each lane with its own stroke past its line, as the drawing keeps it on the straight part of the side.
        let stroke = |edge: usize, leaves: bool| self.graph.lane_reach.get(edge).map_or(0.0, |reach| reach[usize::from(!leaves)]);
        let (low, high) = laid
            .ends
            .iter()
            .filter(|(edge, leaves, _, _)| ends.contains(&(*edge, *leaves)) && (*edge, *leaves) != about)
            .fold((0.0_f64, 0.0_f64), |(low, high), &(edge, leaves, place, _)| {
                let at = hand * place - centre;
                (low.min(at - stroke(edge, leaves)), high.max(at + stroke(edge, leaves)))
            });
        Some((reach(-low), reach(high)))
    }

    pub(crate) fn lane_reach(&self, port: usize, ends: &[(usize, bool)]) -> Option<(i32, i32)> {
        let (laid, lanes) = (self.lanes.get(&port)?, self.parameters.lanes.as_ref()?);
        let hand = self.lane_hand(port);
        let reach = |pixels: f64| (((pixels + lanes.ends) / lanes.rail_pixels).ceil() as i32 - 1).max(0);
        let places: Vec<f64> = laid.ends.iter().filter(|(edge, leaves, _, _)| ends.contains(&(*edge, *leaves))).map(|&(_, _, place, _)| hand * place).collect();
        if places.is_empty() {
            return None;
        }
        let (low, high) = places.iter().fold((0.0_f64, 0.0_f64), |(low, high), &place| (low.min(place), high.max(place)));
        Some((reach(-low), reach(high)))
    }

    /// The port `offset` rails from the start of a side of a node, opened for the port plan when none stands there
    /// (`SlotLayout::port_at`).
    pub fn port_at(&mut self, node: usize, side: Side, offset: i32, extra: bool) -> Option<usize> {
        let id = self.slots.port_at(node, side, offset, self.parameters.port_straight, extra)?;
        if self.port_uses.len() < self.slots.ports.len() {
            self.port_uses.resize(self.slots.ports.len(), Vec::new());
        }
        Some(id)
    }

    /// How many times a route passes straight across a line of another group passing straight.
    pub fn crossings_of(&self, route: &Route) -> usize {
        let occupancy = &self.occupancy;
        route
            .crossings
            .windows(3)
            .filter(|three| {
                let (horizontal_in, horizontal_out) = (three[0].abs_diff(three[1]) == 1, three[1].abs_diff(three[2]) == 1);
                let across = occupancy.straight[axis(!horizontal_in)][three[1]];
                horizontal_in == horizontal_out && across != 0 && across != route.group
            })
            .count()
    }

    /// The same relation laid on `points` between other ports: its crossings, bends and length taken anew, and with
    /// `score.moved_sides` the sides of its new ports — a line moved onto another side is read by the side it takes.
    pub fn moved_route(&self, route: &Route, points: Vec<(i32, i32)>, ports: [usize; 2]) -> Route {
        let crossings = polyline_crossings(&points, self.slots.width);
        let moved_sides = self.parameters.score.moved_sides;
        let [source, target] = ports.map(|port| &self.slots.ports[port]);
        Route {
            source_port: source.id,
            target_port: target.id,
            source_port_key: (source.node, source.side, source.offset),
            target_port_key: (target.node, target.side, target.offset),
            source_side: if moved_sides { source.side } else { route.source_side },
            target_side: if moved_sides { target.side } else { route.target_side },
            bends: points.len() - 2,
            length: crossings.len() - 1,
            crossings,
            points,
            ..route.clone()
        }
    }

    /// The occupancy laid anew from the routes: after a route is taken away, or several are replaced.
    fn rebuild(&mut self) {
        self.rebuild_keeping(BTreeMap::new());
    }

    /// The same, the lanes of the ports in `kept` taken as they were laid: lanes are laid when a route of their port
    /// is, and stand while no route of that port changes.
    fn rebuild_keeping(&mut self, kept: BTreeMap<usize, LaidLanes>) {
        self.occupancy.reset(self.slots.crossing_count(), !self.graph.band_rails.is_empty());
        self.port_uses.iter_mut().for_each(Vec::clear);
        self.port_uses.resize(self.slots.ports.len(), Vec::new());
        // Laid from where they stand: `occupy` reads no route but the one it lays.
        let routes = std::mem::take(&mut self.routes);
        for route in routes.iter().flatten() {
            self.occupy(route);
        }
        self.routes = routes;
        if self.parameters.lanes.is_some() {
            self.lanes.clear();
            self.lane_room.iter_mut().for_each(|room| room.fill(0));
            let ports: BTreeSet<usize> = self.routes.iter().flatten().flat_map(|route| [route.source_port, route.target_port]).collect();
            for (&port, laid) in kept.iter().filter(|(port, _)| ports.contains(port)) {
                self.set_lanes(port, Some(laid.clone()));
            }
            for port in ports.into_iter().filter(|port| !kept.contains_key(port)) {
                self.relay_lanes(port);
            }
        }
        self.changes += 1;
    }

    fn occupy(&mut self, route: &Route) {
        let slots = &self.slots;
        let group = route.group;
        let source = &slots.ports[route.source_port];
        let target = &slots.ports[route.target_port];
        // A port's straight piece is a few crossings: looked up in place.
        let in_stub = |crossing: &usize| source.stub.contains(crossing) || target.stub.contains(crossing);
        let (source_label, target_label) = (source.id as u32 + 1, target.id as u32 + 1);
        let (source_node, target_node) = (source.node as u32 + 1, target.node as u32 + 1);
        let occupancy = &mut self.occupancy;
        let mut journal = self.journal.as_mut();
        fn save(journal: &mut Option<&mut Vec<Undo>>, occupancy: &mut Occupancy, index: usize) {
            occupancy.touch(index);
            if let Some(journal) = journal.as_mut() {
                journal.push(occupancy.saved(index));
            }
        }
        fn bump(owner: &mut [u32], count: &mut [u16], index: usize, group: u32) {
            if owner[index] == 0 {
                owner[index] = group;
            }
            count[index] += 1;
        }
        // Port marks of a segment: the shared mark stays if all owners have one exit (entry) port.
        fn tag(
            exit_port: &mut [u32],
            entry_port: &mut [u32],
            count: u16,
            segment: usize,
            source_label: u32,
            target_label: u32,
        ) {
            if count == 1 {
                exit_port[segment] = source_label;
                entry_port[segment] = target_label;
                return;
            }
            if exit_port[segment] != source_label {
                exit_port[segment] = 0;
            }
            if entry_port[segment] != target_label {
                entry_port[segment] = 0;
            }
        }
        let crossings = &route.crossings;
        for index in 0..crossings.len() - 1 {
            let (a, b) = (crossings[index], crossings[index + 1]);
            if in_stub(&a) && in_stub(&b) {
                continue;
            }
            if a == source.crossing || b == target.crossing {
                continue;
            }
            let (segment, at) = (a.min(b), segment_axis(a, b));
            save(&mut journal, occupancy, segment);
            bump(&mut occupancy.owner[at], &mut occupancy.count[at], segment, group);
            let count = occupancy.count[at][segment];
            tag(&mut occupancy.exit_port[at], &mut occupancy.entry_port[at], count, segment, source_label, target_label);
            tag(&mut occupancy.source_node[at], &mut occupancy.target_node[at], count, segment, source_node, target_node);
        }
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if in_stub(&crossing)
                && crossing != source.exit_crossing
                && crossing != target.exit_crossing
            {
                continue;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            save(&mut journal, occupancy, crossing);
            if arrives_horizontally != leaves_horizontally {
                bump(
                    &mut occupancy.turning,
                    &mut occupancy.turning_count,
                    crossing,
                    group,
                );
            } else {
                let at = axis(arrives_horizontally);
                bump(&mut occupancy.straight[at], &mut occupancy.straight_count[at], crossing, group);
            }
        }
        for (port, outgoing) in [(source, true), (target, false)] {
            for &crossing in &port.stub {
                save(&mut journal, occupancy, crossing);
                occupancy.stub_port[crossing] = port.id as u32 + 1;
                occupancy.stub_count[crossing] += 1;
            }
            if let Some(journal) = journal.as_mut() {
                journal.push(Undo::PortUse(port.id));
            }
            self.port_uses[port.id].push(PortUse {
                edge: route.edge,
                group,
                outgoing,
            });
        }
        self.occupy_zone(route);
    }

    /// Marks the zone of a band: the rails beside every piece as far as its reach, past each bend by the reach too,
    /// not past its ports.
    fn occupy_zone(&mut self, route: &Route) {
        let Some(band) = self.band(route.edge) else { return };
        let (width, height) = (self.slots.width as i32, self.slots.height as i32);
        let points = &route.points;
        let last = points.len().saturating_sub(2);
        for (index, pair) in points.windows(2).enumerate() {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let horizontal = ay == by;
            let (a, b, line) = if horizontal { (ax, bx, ay) } else { (ay, by, ax) };
            // The end of a piece at a port of the route is not passed; a bend is.
            let past = |at_port: bool| if at_port { 0 } else { band.reach };
            let (low, high) = if a <= b {
                (a - past(index == 0), b + past(index == last))
            } else {
                (b - past(index == last), a + past(index == 0))
            };
            for along in low..=high {
                for across in (1..=band.reach).flat_map(|step| [line - step, line + step]) {
                    let (x, y) = if horizontal { (along, across) } else { (across, along) };
                    if x < 0 || y < 0 || x >= width || y >= height {
                        continue;
                    }
                    let crossing = y as usize * width as usize + x as usize;
                    let occupancy = &mut self.occupancy;
                    occupancy.touch(crossing);
                    if let Some(journal) = &mut self.journal {
                        journal.push(Undo::Zone(crossing, [occupancy.zone[0][crossing], occupancy.zone[1][crossing]]));
                    }
                    let zone = &mut occupancy.zone[axis(horizontal)][crossing];
                    *zone = match *zone {
                        0 => route.group,
                        owner if owner == route.group => owner,
                        _ => MIXED_ZONE,
                    };
                }
            }
        }
    }

    /// Whether some relation is a band: the zones are kept.
    fn has_bands(&self) -> bool {
        !self.occupancy.zone[0].is_empty()
    }

    /// A crossing lies in the zone of a band of another group, beside a piece along the axis given or along either.
    fn in_foreign_zone(&self, crossing: usize, horizontal: Option<bool>, group: u32) -> bool {
        let foreign = |zone: u32| zone != 0 && zone != group;
        let occupancy = &self.occupancy;
        match horizontal {
            Some(horizontal) => foreign(occupancy.zone[axis(horizontal)][crossing]),
            None => foreign(occupancy.zone[0][crossing]) || foreign(occupancy.zone[1][crossing]),
        }
    }

    /// A step a → b keeps the bands: it does not run along the zone of a band of another group, and the step of a
    /// band has its reach beside it free.
    fn band_step_clear(&self, route: &RouteContext, a: usize, b: usize) -> bool {
        if !self.has_bands() {
            return true;
        }
        let horizontal = a.abs_diff(b) == 1;
        if self.in_foreign_zone(a, Some(horizontal), route.group) && self.in_foreign_zone(b, Some(horizontal), route.group) {
            return false;
        }
        route.reach == 0 || self.band_room(route, a, b, horizontal)
    }

    /// The rails beside a step of a band, as far as its reach on each side: no node, frame title or frame corner, no
    /// frame border along the step, no turn or port piece of another group, no piece of any group. Beside a port of the
    /// band the border of its node stands: those crossings are not looked at, nor those beyond the slot layout.
    fn band_room(&self, route: &RouteContext, a: usize, b: usize, horizontal: bool) -> bool {
        let slots = &self.slots;
        let occupancy = &self.occupancy;
        let (width, height) = (slots.width as i64, slots.height as i64);
        let ends = [slots.ports[route.source_port].crossing, slots.ports[route.target_port].crossing];
        let own_ports = [route.source_port as u32 + 1, route.target_port as u32 + 1];
        let along_band = if horizontal { HORIZONTAL_FRAME_BAND } else { VERTICAL_FRAME_BAND };
        let foreign = |group: u32| group != 0 && group != route.group;
        // The port piece of a port that only relations of the band's own group use is no obstacle: the branches of a
        // fan block of bands meet its spine beside one another's ports.
        let foreign_stub = |stub: u32| {
            stub != 0
                && !own_ports.contains(&stub)
                && self.port_uses[stub as usize - 1].iter().any(|used| foreign(used.group))
        };
        let beside = |crossing: usize, step: i64| -> Option<usize> {
            let (x, y) = ((crossing as i64) % width, (crossing as i64) / width);
            let (x, y) = if horizontal { (x, y + step) } else { (x + step, y) };
            (x >= 0 && y >= 0 && x < width && y < height).then(|| (y * width + x) as usize)
        };
        for step in (1..=route.reach as i64).flat_map(|step| [-step, step]) {
            let mut sides = [None, None];
            for (side, crossing) in [a, b].into_iter().enumerate() {
                if ends.contains(&crossing) {
                    continue;
                }
                // Beyond the slot layout lies the margin of the picture: nothing stands there.
                let Some(near) = beside(crossing, step) else { continue };
                let flags = slots.flags[near];
                let stub = occupancy.stub_port[near];
                if flags & BLOCKED != 0 || flags & along_band != 0 || foreign(occupancy.turning[near]) || foreign_stub(stub) {
                    return false;
                }
                // Nor the room of the lanes of a port the band does not end at, along the step.
                if self.in_foreign_lanes(route, axis(horizontal), near) {
                    return false;
                }
                sides[side] = Some(near);
            }
            // No piece beside the step, of its own group either: two bands of one group share a track or keep the
            // clearance of two groups — on the rail beside each other they would overlap.
            if let [Some(first), Some(second)] = sides {
                let segment = first.min(second);
                if occupancy.owner[axis(horizontal)][segment] != 0 {
                    return false;
                }
            }
        }
        true
    }

    /// A turn at `crossing` from `previous` to `next` that leads straight into the
    /// target port is the last turn of a band and a line both entering that port by it, the one routed now and one
    /// routed before — or no such pair. The multiport lays them side by side round that turn; on its inner lane the
    /// line's last piece is the band's less the lane, so the band's last piece must hold the band's head, the gap and
    /// the line's head across it and the line's head along it. A line that comes onto the last piece straight, or
    /// from the other side, is not checked: its last piece is longer than the band's.
    fn head_beside_band(&self, edge: usize, target_port: usize, previous: usize, crossing: usize, next: usize) -> bool {
        let gap = self.parameters.band_head_gap;
        let uses = &self.port_uses[target_port];
        if uses.is_empty() {
            return true;
        }
        let point = |at: usize| self.slots.crossing_position(at);
        let (before, corner, after) = (point(previous), point(crossing), point(next));
        let port = &self.slots.ports[target_port];
        let leave = ((after.0 - corner.0).signum(), (after.1 - corner.1).signum());
        let (to_port_x, to_port_y) = (port.x - corner.0, port.y - corner.1);
        // The port ahead of the turn on the line it leaves by: the last piece.
        let ahead = if leave.0 != 0 { to_port_y == 0 && to_port_x.signum() == leave.0 } else { to_port_x == 0 && to_port_y.signum() == leave.1 };
        if !ahead {
            return true;
        }
        let last = (to_port_x.abs() + to_port_y.abs()) as f64;
        let arrive = ((corner.0 - before.0).signum(), (corner.1 - before.1).signum());
        let graph = self.graph;
        uses.iter().filter(|other| !other.outgoing && other.edge != edge).all(|other| {
            let Some(routed) = &self.routes[other.edge] else { return true };
            let points = &routed.points;
            let count = points.len();
            if count < 3 || points[count - 2] != corner {
                return true;
            }
            let (a, b) = (points[count - 3], points[count - 2]);
            if ((b.0 - a.0).signum(), (b.1 - a.1).signum()) != arrive {
                return true;
            }
            let (band, line) = match (graph.band(edge), graph.band(other.edge)) {
                (Some(band), None) => (band, other.edge),
                (None, Some(band)) => (band, edge),
                _ => return true,
            };
            let [along, across] = graph.head_extents.get(line).map_or([0.0; 2], |extents| extents[1]);
            last >= band.head_half + gap + across + along
        })
    }

    /// Every turn of a route keeps a line's head whole beside a band, as `head_beside_band` checks a turn.
    fn keeps_heads_beside_bands(&self, route: &Route) -> bool {
        if self.port_uses[route.target_port].is_empty() {
            return true;
        }
        route.crossings.windows(3).all(|three| {
            let turning = (three[0].abs_diff(three[1]) == 1) != (three[1].abs_diff(three[2]) == 1);
            !turning || self.head_beside_band(route.edge, route.target_port, three[0], three[1], three[2])
        })
    }

    /// A route keeps the bands, as `band_step_clear` checks a step, and turns in the zone of no band of another group.
    fn keeps_bands(&self, route: &Route) -> bool {
        if !self.has_bands() {
            return true;
        }
        let context = RouteContext {
            edge: route.edge,
            group: route.group,
            source_port: route.source_port,
            target_port: route.target_port,
            importance: 0.0,
            reach: self.band(route.edge).map_or(0, |band| band.reach),
        };
        let crossings = &route.crossings;
        crossings.windows(2).all(|pair| self.band_step_clear(&context, pair[0], pair[1]))
            && crossings.windows(3).all(|three| {
                let turning = (three[0].abs_diff(three[1]) == 1) != (three[1].abs_diff(three[2]) == 1);
                !turning || !self.in_foreign_zone(three[1], None, route.group)
            })
    }

    /// A route of another slot layout is valid on this one: the same ports by node, side and offset, frame and node rules
    /// hold. Returns the route with this slot layout's port indexes.
    pub fn adopt(&self, route: &Route) -> Option<Route> {
        let slots = &self.slots;
        let source = slots.port_with_key(
            route.source_port_key.0,
            route.source_port_key.1,
            route.source_port_key.2,
        )?;
        let target = slots.port_with_key(
            route.target_port_key.0,
            route.target_port_key.1,
            route.target_port_key.2,
        )?;
        let edge = &self.graph.edges[route.edge];
        if source.node != edge.source || target.node != edge.target {
            return None;
        }
        let crossings = &route.crossings;
        if crossings[0] != source.crossing || *crossings.last()? != target.crossing {
            return None;
        }
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if crossing >= slots.crossing_count() {
                return None;
            }
            let flags = slots.flags[crossing];
            let in_stub = source.stub.contains(&crossing) || target.stub.contains(&crossing);
            if flags & BLOCKED != 0 && !in_stub {
                return None;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            if arrives_horizontally != leaves_horizontally && flags & FRAME_BANDS != 0 {
                return None;
            }
            if arrives_horizontally && leaves_horizontally && flags & HORIZONTAL_FRAME_BAND != 0 {
                return None;
            }
            if !arrives_horizontally && !leaves_horizontally && flags & VERTICAL_FRAME_BAND != 0 {
                return None;
            }
        }
        Some(Route {
            source_port: source.id,
            target_port: target.id,
            ..route.clone()
        })
    }

    /// Crossing on a shared path, as in the search: the relation came along the shared exit of the source port or the shared
    /// entry of the target port, or leaves onto the shared entry. Foreign occupancy at such a crossing is not checked.
    fn shared_crossing(
        &self,
        source_port: usize,
        target_port: usize,
        previous: usize,
        crossing: usize,
        next: usize,
    ) -> bool {
        let occupancy = &self.occupancy;
        let labels = |a: usize, b: usize| -> (u32, u32) {
            let (segment, at) = (a.min(b), segment_axis(a, b));
            (occupancy.exit_port[at][segment], occupancy.entry_port[at][segment])
        };
        let (source_label, target_label) = (source_port as u32 + 1, target_port as u32 + 1);
        let (arrival_exit, arrival_entry) = labels(previous, crossing);
        let (_, departure_entry) = labels(crossing, next);
        arrival_exit == source_label
            || arrival_entry == target_label
            || departure_entry == target_label
    }

    /// Whether a route between these ports shares an end with every route on the segment: the source node all of them
    /// leave, or the target node all of them enter. Lines on one piece are a fan out of one node or into one node; a
    /// group's line on a stretch a foreign line joined at its own port, or a foreign line on a group's stretch, would
    /// otherwise make a bus that no reader can follow to its end.
    fn shares_an_end(&self, at: usize, segment: usize, source_port: usize, target_port: usize) -> bool {
        let occupancy = &self.occupancy;
        let ports = &self.slots.ports;
        occupancy.source_node[at][segment] == ports[source_port].node as u32 + 1
            || occupancy.target_node[at][segment] == ports[target_port].node as u32 + 1
    }

    /// Step between neighbouring crossings a → b by the compatible rules: a foreign segment is allowed only as
    /// the shared exit of the source port or the shared entry of the target port, and any occupied segment only
    /// where the step's route shares an end with every route on it (`shares_an_end`).
    pub(crate) fn step_allowed(&self, route: &RouteContext, a: usize, b: usize) -> bool {
        let occupancy = &self.occupancy;
        let (segment, at) = (a.min(b), segment_axis(a, b));
        let (owner, exit_port, entry_port) = (occupancy.owner[at][segment], occupancy.exit_port[at][segment], occupancy.entry_port[at][segment]);
        (owner == 0
            || (owner == route.group
                || exit_port == route.source_port as u32 + 1
                || entry_port == route.target_port as u32 + 1)
                && self.shares_an_end(at, segment, route.source_port, route.target_port))
            && self.band_step_clear(route, a, b)
            && self.lane_step_clear(route, a, b)
    }

    /// Inner route crossing by the adopt and compatible rules: came from `previous`, leaving to `next`.
    /// None — forbidden; otherwise the cost of crossing a foreign straight line.
    pub(crate) fn crossing_cost(
        &self,
        route: &RouteContext,
        previous: usize,
        crossing: usize,
        next: usize,
    ) -> Option<f64> {
        let slots = &self.slots;
        let occupancy = &self.occupancy;
        let source = &slots.ports[route.source_port];
        let target = &slots.ports[route.target_port];
        let flags = slots.flags[crossing];
        let in_stub = source.stub.contains(&crossing) || target.stub.contains(&crossing);
        let arrives_horizontally = crossing.abs_diff(previous) == 1;
        let leaves_horizontally = next.abs_diff(crossing) == 1;
        let turning = arrives_horizontally != leaves_horizontally;
        if flags & BLOCKED != 0 && !in_stub {
            return None;
        }
        if turning && flags & FRAME_BANDS != 0 {
            return None;
        }
        if turning && !self.head_beside_band(route.edge, route.target_port, previous, crossing, next) {
            return None;
        }
        if turning && self.has_bands() && self.in_foreign_zone(crossing, None, route.group) {
            return None;
        }
        if turning && (0..2).any(|axis| self.in_foreign_lanes(route, axis, crossing)) {
            return None;
        }
        if !turning && arrives_horizontally && flags & HORIZONTAL_FRAME_BAND != 0 {
            return None;
        }
        if !turning && !arrives_horizontally && flags & VERTICAL_FRAME_BAND != 0 {
            return None;
        }
        if in_stub {
            let stub_port = occupancy.stub_port[crossing];
            let foreign_stub = stub_port != 0
                && stub_port != source.id as u32 + 1
                && stub_port != target.id as u32 + 1;
            return if foreign_stub { None } else { Some(0.0) };
        }
        if occupancy.stub_port[crossing] != 0 {
            return None;
        }
        // A crossing never falls on a turn or a merge: where two lines cross, no line turns, nor joins another onto
        // one level (`makes_junction`). The turn or the merge moves along, a rail off at least, at the cost of bends.
        if self.makes_junction(route, previous, crossing, next) {
            return None;
        }
        if self.shared_crossing(
            route.source_port,
            route.target_port,
            previous,
            crossing,
            next,
        ) {
            return Some(0.0);
        }
        if turning {
            return if self.foreign_route_at(crossing, route.group) { None } else { Some(0.0) };
        }
        let turning_group = occupancy.turning[crossing];
        if turning_group != 0 && turning_group != route.group {
            return None;
        }
        // Crossing a frame border costs as in the score, once on entering its band. Needed crossings are the same for
        // every path between the ends, so pricing all of them steers the router away from extra ones. The borders of
        // the author's grid cost nothing.
        let band = if arrives_horizontally {
            PRICED_VERTICAL_BAND
        } else {
            PRICED_HORIZONTAL_BAND
        };
        let frame = if flags & band != 0 && slots.flags[previous] & band == 0 {
            self.parameters.score.costs.frame_crossing * route.importance
        } else {
            0.0
        };
        let across = occupancy.straight[axis(!arrives_horizontally)][crossing];
        Some(frame
            + if across != 0 && across != route.group {
                self.parameters.score.costs.crossing * route.importance
            } else {
                0.0
            })
    }

    /// A route through `crossing` from `previous` to `next` makes a junction (`crossroads`): two of the lines there
    /// cross and some line turns — a crossing on a turn or on a merge. Lines from all four sides and a turn come
    /// first, a cheap test that every crossroads passes.
    pub(crate) fn makes_junction(&self, route: &RouteContext, previous: usize, crossing: usize, next: usize) -> bool {
        let width = self.slots.width;
        let occupancy = &self.occupancy;
        let side_of = |other: usize| side_toward(crossing, other, width);
        let mut sides = [false; SIDES];
        sides[side_of(previous)] = true;
        sides[side_of(next)] = true;
        let [horizontal, vertical] = &occupancy.owner;
        if crossing % width > 0 && horizontal[crossing - 1] != 0 {
            sides[LEFT] = true;
        }
        if crossing % width + 1 < width && horizontal[crossing] != 0 {
            sides[RIGHT] = true;
        }
        if crossing >= width && vertical[crossing - width] != 0 {
            sides[UP] = true;
        }
        if crossing + width < vertical.len() && vertical[crossing] != 0 {
            sides[DOWN] = true;
        }
        let turning = (previous.abs_diff(crossing) == 1) != (next.abs_diff(crossing) == 1);
        if !sides.iter().all(|&side| side) || !(turning || occupancy.turning[crossing] != 0) {
            return false;
        }
        // Every line is read by its sides, of its own group too: a member of a bundle that joins its mates onto one
        // level where a line of the group crosses reads as a line that stops there all the same. A line of another
        // look at one port with the route is spared: lines of several looks are never drawn as one — the port plan
        // parts them onto ports of their own, or the lanes side by side —, and their fork at the port goes with it.
        let plain = None;
        let look = |edge: usize| self.graph.line_keys.get(edge).unwrap_or(&plain);
        let apart = |other: &Route, leaving: bool| !crate::looks::LineKey::compatible(look(other.edge), look(route.edge), leaving);
        let mut lines = vec![[side_of(previous), side_of(next)]];
        for other in self.routes.iter().flatten() {
            if other.edge == route.edge {
                continue;
            }
            if let Some(index) = other.crossings.iter().position(|&point| point == crossing) {
                if other.source_port == route.source_port && apart(other, true)
                    || other.target_port == route.target_port && apart(other, false)
                {
                    return false;
                }
                lines.push(line_sides(other, index, width));
            }
        }
        crossroads(&lines)
    }

    /// Group of segment a → b if it is occupied: for the reuse cost.
    pub(crate) fn step_owner(&self, a: usize, b: usize) -> u32 {
        self.occupancy.owner[segment_axis(a, b)][a.min(b)]
    }

    /// How far the lanes the routing laid carry the line of `edge` off its routed line at either end, pixels: 0
    /// without lanes.
    pub(crate) fn lane_offset(&self, edge: usize) -> f64 {
        self.lanes.values().flat_map(|laid| laid.ends.iter()).filter(|end| end.0 == edge).map(|end| end.2.abs()).fold(0.0, f64::max)
    }

    /// A route can be laid over an occupied slot layout: no shared segments with foreign groups and no touching.
    pub fn compatible(&self, route: &Route) -> bool {
        let slots = &self.slots;
        let occupancy = &self.occupancy;
        let group = route.group;
        let source = &slots.ports[route.source_port];
        let target = &slots.ports[route.target_port];
        let crossings = &route.crossings;
        for index in 0..crossings.len() - 1 {
            let (a, b) = (crossings[index], crossings[index + 1]);
            let (segment, at) = (a.min(b), segment_axis(a, b));
            let owner = occupancy.owner[at][segment];
            // Of its own group or not, a route joins only lines that share an end with it: never a bus.
            if owner != 0 && !self.shares_an_end(at, segment, route.source_port, route.target_port) {
                return false;
            }
            if owner != 0 && owner != group {
                // A shared exit or entry of its own port is allowed.
                let (exit_port, entry_port) = (occupancy.exit_port[at][segment], occupancy.entry_port[at][segment]);
                if exit_port != route.source_port as u32 + 1
                    && entry_port != route.target_port as u32 + 1
                {
                    return false;
                }
            }
        }
        let context = RouteContext {
            edge: route.edge,
            group,
            source_port: route.source_port,
            target_port: route.target_port,
            importance: 0.0,
            reach: self.band(route.edge).map_or(0, |band| band.reach),
        };
        for index in 1..crossings.len() - 1 {
            let crossing = crossings[index];
            if source.stub.contains(&crossing) || target.stub.contains(&crossing) {
                let stub_port = occupancy.stub_port[crossing];
                if stub_port != 0
                    && stub_port != source.id as u32 + 1
                    && stub_port != target.id as u32 + 1
                {
                    return false;
                }
                continue;
            }
            if occupancy.stub_port[crossing] != 0 {
                return false;
            }
            let arrives_horizontally = crossings[index].abs_diff(crossings[index - 1]) == 1;
            let leaves_horizontally = crossings[index + 1].abs_diff(crossings[index]) == 1;
            // A crossing never falls on a turn or a merge, as in the search.
            if self.makes_junction(&context, crossings[index - 1], crossing, crossings[index + 1]) {
                return false;
            }
            // On a shared path the crossing is shared, as in the search.
            if self.shared_crossing(
                route.source_port,
                route.target_port,
                crossings[index - 1],
                crossing,
                crossings[index + 1],
            ) {
                continue;
            }
            if arrives_horizontally != leaves_horizontally {
                if self.foreign_route_at(crossing, group) {
                    return false;
                }
            } else if occupancy.turning[crossing] != 0 && occupancy.turning[crossing] != group {
                return false;
            }
        }
        self.keeps_bands(route)
            && self.keeps_heads_beside_bands(route)
            && self.keeps_lanes(route)
            && !self.touches_beside(route.source_port, route.edge, true, route.points.len() == 2)
            && !self.touches_beside(route.target_port, route.edge, false, route.points.len() == 2)
            && !self.lanes_touch_beside(route, route.source_port)
            && !self.lanes_touch_beside(route, route.target_port)
            && !self.splits_a_shared_port(route)
    }

    /// Whether `route` shares a port with a line of another trunk group — lanes of a multiport — where the two come
    /// along the side from opposite ways about the end of a third relation, which crosses one of them whatever the
    /// order of the ends (`hubs::shared_crossings`): the side holds no order without a crossing.
    fn splits_a_shared_port(&self, route: &Route) -> bool {
        let group = self.trunk_group(route.edge);
        let shared = |port: usize| self.port_uses[port].iter().any(|other| other.edge != route.edge && self.trunk_group(other.edge) != group);
        ((shared(route.source_port) || shared(route.target_port)) && crate::routing::hubs::shared_crossings(self.graph(), self, route) > 0)
            || [route.source_port, route.target_port].into_iter().any(|port| self.between_lanes(route, port))
    }

    /// Whether the end of `route` at `port` stands, off their port, between the ways of the lanes of a multiport of
    /// its side — lines of two trunk groups or more, other than its own, that come along the side from opposite
    /// ways: whatever the order of the ends, its line crosses one of them. As a lane of that port it crosses none:
    /// the lanes stand in the order their lines fork.
    fn between_lanes(&self, route: &Route, port: usize) -> bool {
        let own = &self.slots.ports[port];
        let group = self.trunk_group(route.edge);
        let vertical = own.side == LEFT || own.side == RIGHT;
        let level = |x: i32, y: i32| if vertical { y } else { x };
        let at = level(own.x, own.y);
        let node_box = &self.slots.node_boxes[own.node];
        let (low, high) = if vertical { (node_box.y0 as i32, node_box.y1 as i32) } else { (node_box.x0 as i32, node_box.x1 as i32) };
        self.side_ports(port).filter(|&other| other != port).any(|other| {
            let uses = &self.port_uses[other];
            let foreign: BTreeSet<u32> = uses.iter().filter(|user| user.edge != route.edge).map(|user| self.trunk_group(user.edge)).filter(|&other| other != group).collect();
            if foreign.len() < 2 {
                return false;
            }
            // Where each lane comes along the side from: the level of the piece after its end piece.
            let ways: Vec<i32> = uses
                .iter()
                .filter_map(|user| {
                    let laid = self.routes[user.edge].as_ref()?;
                    let points = &laid.points;
                    (points.len() > 2).then(|| {
                        let (x, y) = if user.outgoing { points[2] } else { points[points.len() - 3] };
                        level(x, y).clamp(low, high)
                    })
                })
                .collect();
            let (Some(&first), Some(&last)) = (ways.iter().min(), ways.iter().max()) else { return false };
            first < at && at < last
        })
    }

    /// Whether `route` joins ends at `port` whose lanes, laid with it as the picture lays them (`lay_lanes`), reach the
    /// end of another relation at another port of the side: the lanes the end brings move the ends already there, which
    /// `touches_beside` — the end's own reach — does not see. One measure with the picture: the lanes as drawn.
    fn lanes_touch_beside(&self, route: &Route, port: usize) -> bool {
        if !self.parameters.head_room || self.port_uses[port].iter().all(|other| other.edge == route.edge) {
            return false;
        }
        let Some((laid, _)) = self.lay_lanes(port, Some(route)) else { return false };
        let leaves = port == route.source_port;
        let mut ends: Vec<(usize, bool)> = self.port_uses[port].iter().filter(|other| other.edge != route.edge).map(|other| (other.edge, other.outgoing)).collect();
        ends.push((route.edge, leaves));
        let (before, after) = self.extent_with(port, Some(&laid), ends, false);
        let offset = self.slots.ports[port].offset;
        self.side_ports(port).any(|other| {
            let theirs: Vec<(usize, bool)> = self.port_uses[other].iter().filter(|other_use| other_use.edge != route.edge).map(|other_use| (other_use.edge, other_use.outgoing)).collect();
            if other == port || theirs.is_empty() {
                return false;
            }
            let (their_before, their_after) = self.end_extent(other, theirs);
            let apart = f64::from(self.slots.ports[other].offset - offset);
            if apart > 0.0 { apart < after + their_before - EPSILON } else { -apart < before + their_after - EPSILON }
        })
    }
}

/// The lanes of a multiport in the routing (`RouterParameters::lanes`): the routing lays them as the picture will draw
/// them, lays a route only where their room is free, and keeps that room from the routes laid after.
impl Router<'_> {
    /// The lanes of the ends at `port` as the multiport lays them (`multiport::port_lanes`), with `route` among them in
    /// place of the route of its relation, and whether their room is free; none when the port needs none — its ends
    /// share one look. The bundle stands across its routed line where its room is free, the first of: its band on
    /// that line, straight on as the band came; the lanes about their middle; the bundle wholly on one side of the line,
    /// then on the other. Lanes about a line held at a shared far port stay so. With no free place the bundle stands as
    /// the first of them that keeps every end piece the room of its corner and its head, else as the first, and its
    /// room is not free.
    ///
    /// The room of an end is the strip beside every piece it runs with the bundle, from its routed line to its lane —
    /// past the first piece into a port with a band, to the band's lane too —, as wide as its stroke: its head along
    /// the head's room from the port, its body beyond. It is free when the stroke lies on no band of a relation of no
    /// group at the port and in no room of the lanes of another port, and the stroke with the clear room of a line
    /// beyond it holds no node, frame border along it, piece along it, turn or port piece of such a relation, and no
    /// piece across it that does not cross the routed line there: a lane makes no crossing the routes do not make. And
    /// the lanes of a port with a band stand on the straight part of its side, a lane that carries a line's far end
    /// leaves it on the straight part of its side, and the piece an end leaves the bundle by keeps a length. The room
    /// laid is the stroke with the clear room beyond it.
    /// Whether the band of `route`, at its end on `port`, holds its chain's level: at that end, or across its straight
    /// line at the far end, the next band of its chain (`DiagramGraph::chain_partners`) runs on through the opposite
    /// side of the node at the same level. The lanes of the port then stand about it (`multiport::port_lanes`).
    fn holds_chain_level(&self, route: &Route, port: usize) -> bool {
        let graph = self.graph;
        if graph.band_chains.is_empty() || graph.band(route.edge).is_none() {
            return false;
        }
        let at_source = route.source_port == port;
        let ends: &[bool] = if route.points.len() == 2 { &[at_source, !at_source] } else { std::slice::from_ref(&at_source) };
        ends.iter().any(|&source| {
            let own = &self.slots.ports[if source { route.source_port } else { route.target_port }];
            // The bands that run on from this end: those entering its source, those leaving its target.
            graph.chain_partners(route.edge, !source).iter().any(|&partner| {
                let Some(next) = self.routes[partner].as_ref() else { return false };
                let theirs = &self.slots.ports[if source { next.target_port } else { next.source_port }];
                let level = |port: &crate::slots::Port| if side_axis(own.side) == Axis::Down { port.x } else { port.y };
                theirs.node == own.node && theirs.side == OPPOSITE_SIDE[own.side] && level(theirs) == level(own)
            })
        })
    }

    fn lay_lanes(&self, port: usize, route: Option<&Route>) -> Option<(LaidLanes, bool)> {
        let parameters = self.parameters.lanes.as_ref()?;
        let replaced = |edge: usize| route.is_some_and(|route| route.edge == edge);
        let at_port = |route: &Route| route.source_port == port || route.target_port == port;
        let uses = &self.port_uses[port];
        if uses.iter().all(|used| replaced(used.edge)) {
            return None;
        }
        let mut edges: Vec<usize> = uses.iter().map(|used| used.edge).filter(|&edge| !replaced(edge)).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut routes: Vec<&Route> = edges.into_iter().filter_map(|edge| self.routes[edge].as_ref()).filter(|route| at_port(route)).collect();
        routes.extend(route.filter(|route| at_port(route)));
        if routes.len() < 2 {
            return None;
        }
        let graph = self.graph;
        let keys = &graph.line_keys;
        let leaves = |route: &Route| route.source_port == port;
        // Ends of one look and one way stand on one line, a band among them too: no lanes; the picture moves them onto
        // the straight part of the side as before. An end that enters and one that leaves stand in lanes of their own.
        let look = |route: &Route| (leaves(route), parameters.looks[route.edge][usize::from(!leaves(route))]);
        if routes.iter().all(|other| look(other) == look(routes[0])) {
            return None;
        }
        let banded = routes.iter().any(|other| parameters.bands[other.edge]);
        let rail = parameters.rail_pixels;
        let ends: Vec<End> = routes
            .iter()
            .map(|route| {
                let mut points: Vec<[f64; 2]> = route.points.iter().map(|&(x, y)| [x as f64 * rail, y as f64 * rail]).collect();
                if !leaves(route) {
                    points.reverse();
                }
                End { edge: route.edge, leaves: leaves(route), runs: crate::routing::multiport::runs(&points) }
            })
            .collect();
        if ends.iter().any(|end| end.runs.is_empty()) {
            return None;
        }
        let far = |route: &Route| if leaves(route) { route.target_port } else { route.source_port };
        let far_shared = |index: usize| {
            let (edge, at) = (routes[index].edge, far(routes[index]));
            self.port_uses[at].iter().any(|used| used.edge != edge && !replaced(used.edge))
                || route.is_some_and(|route| route.edge != edge && (route.source_port == at || route.target_port == at))
        };
        // The routing's own lanes: the picture's keeping off another port's lines is not laid here.
        let gap = LaneGap { lines: parameters.lines, band: parameters.band, bands: &parameters.bands, keep_off: false, apart: 0.0 };
        // A band that holds its chain's level sets the centre of the lanes, as the picture stands them
        // (`finish::chain_held`): the chain the plan levels on the rails stays level as drawn.
        let chain = routes.iter().position(|other| self.holds_chain_level(other, port));
        let lanes = crate::routing::multiport::port_lanes(&ends, keys, &gap, &parameters.bands, &graph.lane_reach, far_shared, chain, false)?;
        let slots = &self.slots;
        let occupancy = &self.occupancy;
        // The lanes, each its stroke wide, on the straight part of the side of the port at `at`, moved along it by
        // `deltas` from the port, pixels.
        let on_straight = |at: usize, horizontal_out: bool, deltas: &[(f64, f64)]| {
            let port = &slots.ports[at];
            let Some(node) = slots.node_boxes.get(port.node) else { return true };
            let corner = crate::looks::corner_extent(crate::looks::NODE_CORNER_RADIUS, (node.x1 - node.x0) * rail, (node.y1 - node.y0) * rail);
            let (low, high, middle) = match horizontal_out {
                true => (node.y0, node.y1, port.y),
                false => (node.x0, node.x1, port.x),
            };
            let (low, high, middle) = (low * rail + corner, high * rail - corner, middle as f64 * rail);
            deltas.iter().all(|&(delta, reach)| low - EPSILON <= middle + delta - reach && middle + delta + reach <= high + EPSILON)
        };
        // A far end the lane moves by `delta` along its side, pixels, keeps clear of the ends at the other ports of that
        // side — its reach, theirs as drawn (`drawn_extent`) and the gap: the lane never brings it onto them.
        let clear_beside = |at: usize, edge: usize, horizontal_out: bool, delta: f64, reach: f64| {
            let port = &slots.ports[at];
            let along = |other: &crate::slots::Port| f64::from(if horizontal_out { other.y } else { other.x }) * rail;
            let here = along(port) + delta;
            let gap = self.parameters.band_head_gap / 2.0 * rail;
            self.side_ports(at).filter(|&other| other != at).all(|other| {
                let ends: Vec<(usize, bool)> = self.port_uses[other].iter().filter(|other_use| other_use.edge != edge).map(|other_use| (other_use.edge, other_use.outgoing)).collect();
                if ends.is_empty() {
                    return true;
                }
                let (before, after) = self.drawn_extent(other, ends);
                let there = along(&slots.ports[other]);
                if there > here { there - here >= reach + gap + before * rail - EPSILON } else { here - there >= reach + gap + after * rail - EPSILON }
            })
        };
        let groups: Vec<u32> = routes.iter().map(|route| route.group).collect();
        let foreign = |group: u32| group != 0 && !groups.contains(&group);
        // The crossings of the bundle's routes: a line of their group off them — a relation of the fan bound for
        // another port — is a line of its own beside the lanes, and its end would touch theirs.
        let mut bundle_cells: Vec<usize> = routes.iter().flat_map(|route| route.crossings.iter().copied()).collect();
        bundle_cells.sort_unstable();
        bundle_cells.dedup();
        let in_way = |group: u32, cell: usize| foreign(group) || (group != 0 && bundle_cells.binary_search(&cell).is_err());
        let own_ports: Vec<u32> = routes.iter().flat_map(|route| [route.source_port as u32 + 1, route.target_port as u32 + 1]).collect();
        // The band the lanes stand about first: the one that holds its chain's level, else the first band.
        let band = chain.or_else(|| (0..ends.len()).find(|&index| parameters.bands[ends[index].edge]));
        let (width, height) = (slots.width as i32, slots.height as i32);
        let origin = (slots.ports[port].x, slots.ports[port].y);
        let first = ends[0].runs[0].direction;
        // The widest body of a relation of another group, pixels: how far beyond its room a lane looks.
        let widest = parameters.group_bodies.iter().copied().fold(0.0, f64::max) + parameters.lines;
        // A corner on the bundle moves along the piece before it by the lane of the piece after it, and along the piece
        // after it by the lane of the piece before it: the piece at either end keeps what its corner and its head need
        // (`lines::end_piece_room`), or the length it was routed with.
        let keeps_room = |end: &End, place: f64, shared: f64| -> bool {
            if graph.end_piece_room.is_empty() || end.runs.len() < 2 {
                return true;
            }
            let (runs, last) = (&end.runs, end.runs.len() - 1);
            let on = |run_index: usize| runs[..run_index].iter().map(|run| run.length).sum::<f64>() < shared - EPSILON;
            let moved = |by: usize, piece: usize| {
                let unit = crate::routing::multiport::right_of(runs[by].direction);
                place * (unit[0] * runs[piece].direction.0 as f64 + unit[1] * runs[piece].direction.1 as f64)
            };
            let room = graph.end_piece_room[end.edge];
            let (here, there) = (room[usize::from(!end.leaves)], room[usize::from(end.leaves)]);
            let keeps = |length: f64, drawn: f64, room: f64| drawn > room.min(length) - EPSILON;
            (!on(1) || keeps(runs[0].length, runs[0].length + moved(1, 0), here)) && (!on(last - 1) || keeps(runs[last].length, runs[last].length - moved(last - 1, last), there))
        };
        // Whether the lanes at `places` find their room free, the crossings of the room pushed to `cells`; `stop` —
        // at the first thing in the way.
        let fit = |places: &[f64], cells: &mut Vec<(usize, usize)>, stop: bool| -> bool {
            let mut free = true;
            if banded {
                let along = usize::from(first.0 != 0);
                let unit = crate::routing::multiport::right_of(first)[along];
                let deltas: Vec<(f64, f64)> = places.iter().zip(&lanes.reaches).map(|(&place, &reach)| (unit * place, reach)).collect();
                free &= on_straight(port, first.0 != 0, &deltas);
            }
            for (index, end) in ends.iter().enumerate() {
                let (place, shared) = (places[index], lanes.shared[index]);
                let mut start = 0.0;
                for (run_index, run) in end.runs.iter().enumerate() {
                    if start >= shared - EPSILON {
                        // The corner before this run moves across the run before it by the lane: along this run or
                        // against it.
                        let unit = crate::routing::multiport::right_of(end.runs[run_index - 1].direction);
                        let along = unit[0] * run.direction.0 as f64 + unit[1] * run.direction.1 as f64;
                        free &= run.length - place * along > EPSILON;
                        break;
                    }
                    start += run.length;
                }
                free &= keeps_room(end, place, shared);
                if crate::routing::multiport::to_far_end(&end.runs, shared) {
                    // The lane carries the whole line: the lanes laid at its far end must carry it alike — walked
                    // from there its right is the other way —, or the picture keeps it at one of the two.
                    let far_place = self.lanes.get(&far(routes[index])).and_then(|laid| laid.ends.iter().find(|other| other.0 == end.edge && other.1 != end.leaves)).map(|other| other.2);
                    free &= far_place.is_none_or(|far_place| (place + far_place).abs() < EPSILON);
                    if place != 0.0 {
                        let last = end.runs[end.runs.len() - 1].direction;
                        let along = usize::from(last.0 != 0);
                        let delta = crate::routing::multiport::right_of(end.runs[0].direction)[along] * place;
                        free &= on_straight(far(routes[index]), last.0 != 0, &[(delta, lanes.reaches[index])]);
                        free &= clear_beside(far(routes[index]), end.edge, last.0 != 0, delta, lanes.reaches[index]);
                    }
                }
            }
            if !free && stop {
                return false;
            }
            let band_place = band.map(|band| places[band]);
            for (index, end) in ends.iter().enumerate() {
                let (place, shared) = (places[index], lanes.shared[index]);
                let edge = end.edge;
                let at_end = usize::from(!end.leaves);
                // The stroke: the head along its room from the port, the body beyond.
                let (head, head_room) = (lanes.reaches[index], graph.lane_heads.get(edge).map_or(0.0, |heads| heads[at_end]));
                let body = graph.lane_bodies.get(edge).copied().unwrap_or(crate::looks::RELATION_WIDTH / 2.0).min(head);
                let (mut point, mut start) = (origin, 0.0);
                let last = end.runs.len() - 1;
                for (run_index, run) in end.runs.iter().enumerate() {
                    if start >= shared - EPSILON {
                        break;
                    }
                    let length = (run.length / rail).round() as i32;
                    let (dx, dy) = (run.direction.0 as i32, run.direction.1 as i32);
                    let horizontal = dy == 0;
                    let (along_axis, across_axis) = (axis(horizontal), axis(!horizontal));
                    let along_band = if horizontal { HORIZONTAL_FRAME_BAND } else { VERTICAL_FRAME_BAND };
                    let back = if horizontal { 1 } else { slots.width };
                    let anchor = band_place.filter(|_| run_index > 0 && !end.leaves);
                    let near = [place].into_iter().chain(anchor).fold(f64::INFINITY, f64::min);
                    let far_side = [place].into_iter().chain(anchor).fold(f64::NEG_INFINITY, f64::max);
                    // Along the piece: off the port it starts at; the far end of a line stands on its node's side. A
                    // corner between two pieces on the bundle moves along each by the lane of the other: the room runs
                    // on past it by as much.
                    let corner = (place.abs() / rail).ceil() as i32;
                    let next_on = run_index < last && start + run.length < shared - EPSILON;
                    let from = if run_index == 0 { 1 } else { -corner };
                    let to = if run_index == last { length - 1 } else if next_on { length + corner } else { length };
                    for walked in from..=to {
                        // At the port the room keeps another end off the head: the stub of a port there is closed.
                        let at_head = start + walked as f64 * rail < head_room + rail;
                        let (reach, clear) = if at_head { (head, parameters.ends) } else { (body, parameters.clear) };
                        // The stroke; the room: the stroke, the routed line and the clear room of a line beyond; and how
                        // far a body of another group may reach into it.
                        let (stroke_low, stroke_high) = (near - reach, far_side + reach);
                        let (low, high) = (stroke_low.min(0.0) - clear, stroke_high.max(0.0) + clear);
                        let (scan_low, scan_high) = (low.min(stroke_low - widest), high.max(stroke_high + widest));
                        for step in (scan_low / rail).floor() as i32..=(scan_high / rail).ceil() as i32 {
                            let offset = step as f64 * rail;
                            if step == 0 {
                                continue;
                            }
                            let (x, y) = (point.0 + dx * walked - dy * step, point.1 + dy * walked + dx * step);
                            if x < 0 || y < 0 || x >= width || y >= height {
                                continue;
                            }
                            let cell = (y * width + x) as usize;
                            let in_room = low + EPSILON < offset && offset < high - EPSILON;
                            // A body of `group` on this rail, along the piece, comes into the stroke.
                            let body_in = |group: u32| {
                                in_way(group, cell) && {
                                    let body = parameters.group_bodies.get(group as usize).copied().unwrap_or(crate::looks::RELATION_WIDTH / 2.0) + parameters.lines;
                                    offset - body < stroke_high - EPSILON && offset + body > stroke_low + EPSILON
                                }
                            };
                            let owners = [Some(cell), cell.checked_sub(back)].into_iter().flatten().map(|segment| occupancy.owner[along_axis][segment]);
                            let along = body_in(occupancy.straight[along_axis][cell]) || owners.into_iter().any(body_in) || body_in(occupancy.turning[cell]);
                            let on_stroke = stroke_low - EPSILON <= offset && offset <= stroke_high + EPSILON;
                            let lanes_there = self.lane_room[along_axis][cell];
                            let taken = along
                                || (in_room && {
                                    let on_line = ((point.1 + dy * walked) * width + point.0 + dx * walked) as usize;
                                    let stub = occupancy.stub_port[cell];
                                    let across = occupancy.straight[across_axis][cell];
                                    slots.flags[cell] & (BLOCKED | along_band) != 0
                                        || (stub != 0 && !own_ports.contains(&stub))
                                        || (foreign(across) && occupancy.straight[across_axis][on_line] != across)
                                })
                                || (on_stroke && lanes_there != 0 && lanes_there != port as u32 + 1);
                            if taken {
                                free = false;
                                if stop {
                                    return false;
                                }
                            }
                            if !in_room {
                                continue;
                            }
                            cells.push((along_axis, cell));
                        }
                    }
                    point = (point.0 + dx * length, point.1 + dy * length);
                    start += run.length;
                }
            }
            free
        };
        // Where the bundle may stand across its routed line, in the order tried; about their middle, moved onto the
        // straight part of a band's side when they do not fit there, as the picture moved them.
        let held = lanes.held.iter().any(|&held| held);
        let (least, most) = lanes.places.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), &place| (least.min(place), most.max(place)));
        let onto_side = banded.then(|| {
            let along = usize::from(first.0 != 0);
            let unit = crate::routing::multiport::right_of(first)[along];
            let at = &slots.ports[port];
            let node = slots.node_boxes.get(at.node)?;
            let corner = crate::looks::corner_extent(crate::looks::NODE_CORNER_RADIUS, (node.x1 - node.x0) * rail, (node.y1 - node.y0) * rail);
            let (low, high, middle) = if along == 1 { (node.y0, node.y1, at.y) } else { (node.x0, node.x1, at.x) };
            let (low, high, middle) = (low * rail + corner, high * rail - corner, middle as f64 * rail);
            let ends_at = |sign: f64| lanes.places.iter().zip(&lanes.reaches).map(move |(place, reach)| middle + unit * place + sign * reach);
            let (start, end) = (ends_at(-1.0).fold(f64::INFINITY, f64::min), ends_at(1.0).fold(f64::NEG_INFINITY, f64::max));
            let moved = if end - start > high - low { None } else if end > high { Some(high - end) } else if start < low { Some(low - start) } else { None };
            moved.map(|moved| moved * unit)
        }).flatten();
        let mut shifts: Vec<f64> = Vec::new();
        let candidates = [band.filter(|_| !held).map(|band| -lanes.places[band]), Some(0.0), onto_side.filter(|_| !held), (!held).then_some(-least), (!held).then_some(-most)];
        for shift in candidates.into_iter().flatten() {
            if !shifts.iter().any(|&other| (other - shift).abs() < EPSILON) {
                shifts.push(shift);
            }
        }
        let moved = |shift: f64| -> Vec<f64> { lanes.places.iter().map(|place| place + shift).collect() };
        let mut cells = Vec::new();
        let mut chosen = None;
        for &shift in &shifts {
            cells.clear();
            if fit(&moved(shift), &mut cells, true) {
                chosen = Some(shift);
                break;
            }
        }
        let free = chosen.is_some();
        // With no free place the bundle stands as the first that keeps every end piece its corner and its head — a
        // corner on the line's one radius, whatever routing laid the line —, else as the first.
        let kept = |shift: f64| moved(shift).iter().zip(&ends).zip(&lanes.shared).all(|((&place, end), &shared)| keeps_room(end, place, shared));
        let fallback = shifts.iter().copied().find(|&shift| kept(shift)).unwrap_or(shifts[0]);
        let places = moved(chosen.unwrap_or(fallback));
        if !free {
            cells.clear();
            fit(&places, &mut cells, false);
        }
        let laid_ends = (0..ends.len()).map(|index| (ends[index].edge, ends[index].leaves, places[index], lanes.shared[index])).collect();
        Some((LaidLanes { ends: laid_ends, cells }, free))
    }

    /// Lays the lanes of a port again, as its routes stand now, and marks their room.
    fn relay_lanes(&mut self, port: usize) {
        let laid = self.lay_lanes(port, None).map(|(laid, _)| laid);
        self.put_lanes(port, laid);
    }

    /// The lanes of a port laid as given, recorded for a rollback.
    fn put_lanes(&mut self, port: usize, laid: Option<LaidLanes>) {
        if laid.is_none() && !self.lanes.contains_key(&port) {
            return;
        }
        let old = self.lanes.get(&port).cloned();
        if let Some(journal) = &mut self.journal {
            journal.push(Undo::Lanes(port, old));
        }
        self.set_lanes(port, laid);
    }

    /// The lanes of a port and their room: the old ones taken away, these marked.
    fn set_lanes(&mut self, port: usize, laid: Option<LaidLanes>) {
        let mark = port as u32 + 1;
        if let Some(old) = self.lanes.remove(&port) {
            for (axis, cell) in old.cells {
                if self.lane_room[axis][cell] == mark {
                    self.lane_room[axis][cell] = 0;
                }
            }
        }
        if let Some(laid) = laid {
            for &(axis, cell) in &laid.cells {
                if self.lane_room[axis][cell] == 0 {
                    self.lane_room[axis][cell] = mark;
                }
            }
            self.lanes.insert(port, laid);
        }
    }

    /// Whether the room of the lanes at a crossing, beside pieces along `axis`, belongs to a port the route does not
    /// end at.
    fn in_foreign_lanes(&self, route: &RouteContext, axis: usize, crossing: usize) -> bool {
        let port = self.lane_room[axis].get(crossing).copied().unwrap_or(0);
        port != 0 && port != route.source_port as u32 + 1 && port != route.target_port as u32 + 1
    }

    /// A step a → b does not run along the room of the lanes of a port the route does not end at.
    fn lane_step_clear(&self, route: &RouteContext, a: usize, b: usize) -> bool {
        let axis = segment_axis(a, b);
        !(self.in_foreign_lanes(route, axis, a) && self.in_foreign_lanes(route, axis, b))
    }

    /// A route keeps the lanes: it runs along and turns in the room of the lanes of no port it does not end at, and
    /// the lanes of its two ports with it among them find their room free.
    fn keeps_lanes(&self, route: &Route) -> bool {
        if self.parameters.lanes.is_none() {
            return true;
        }
        let context = RouteContext {
            edge: route.edge,
            group: route.group,
            source_port: route.source_port,
            target_port: route.target_port,
            importance: 0.0,
            reach: 0,
        };
        let crossings = &route.crossings;
        crossings.windows(2).all(|pair| self.lane_step_clear(&context, pair[0], pair[1]))
            && crossings.windows(3).all(|three| {
                let turning = (three[0].abs_diff(three[1]) == 1) != (three[1].abs_diff(three[2]) == 1);
                !turning || !(0..2).any(|axis| self.in_foreign_lanes(&context, axis, three[1]))
            })
            && [route.source_port, route.target_port].into_iter().all(|port| {
                let Some((laid, free)) = self.lay_lanes(port, Some(route)) else { return true };
                crate::stats::add(&crate::stats::LANE_CHECKS, 1);
                if !free {
                    crate::stats::add(&crate::stats::LANE_REFUSALS, 1);
                    return false;
                }
                let mut cache = self.lane_cache.borrow_mut();
                cache.retain(|entry| entry.0 == self.changes && entry.2 == route.edge);
                cache.push((self.changes, port, route.edge, route.crossings.clone(), laid));
                true
            })
    }

    /// Whether the lanes of `port`, with `route` among them, find no free place (`lay_lanes`).
    pub(crate) fn lanes_refuse(&self, route: &Route, port: usize) -> bool {
        self.parameters.lanes.is_some() && self.lay_lanes(port, Some(route)).is_some_and(|(_, free)| !free)
    }

    /// By relation, at its source and at its target: the place of its lane as laid, pixels, to the right walking from
    /// the port; none off a multiport, or when the routing lays no lanes.
    pub fn lane_places(&self) -> Vec<[Option<f64>; 2]> {
        if self.parameters.lanes.is_none() {
            return Vec::new();
        }
        let mut places = vec![[None; 2]; self.routes.len()];
        for laid in self.lanes.values() {
            for &(edge, leaves, place, _) in &laid.ends {
                places[edge][usize::from(!leaves)] = Some(place);
            }
        }
        places
    }

    /// The crossings the room of the lanes covers: whether the pieces beside it are horizontal, and the crossing.
    pub fn lane_cells(&self) -> impl Iterator<Item = (bool, (i32, i32))> + '_ {
        self.lanes.values().flat_map(|laid| laid.cells.iter()).map(|&(axis, cell)| (axis == Axis::Right as usize, self.slots.crossing_position(cell)))
    }

    /// How far every piece of a route stands from its routed line as the lanes lay it, rails, to the right walking from
    /// its source; none when no piece moves.
    pub fn lane_shifts(&self, route: &Route) -> Option<Vec<f64>> {
        let rail = self.parameters.lanes.as_ref()?.rail_pixels;
        let count = route.points.len().checked_sub(1)?;
        let length = |piece: usize| {
            let ((ax, ay), (bx, by)) = (route.points[piece], route.points[piece + 1]);
            ((bx - ax).abs() + (by - ay).abs()) as f64 * rail
        };
        let mut shifts: Vec<Option<f64>> = vec![None; count];
        for (port, leaves) in [(route.source_port, true), (route.target_port, false)] {
            let Some(laid) = self.lanes.get(&port) else { continue };
            let Some(&(_, _, place, shared)) = laid.ends.iter().find(|end| end.0 == route.edge && end.1 == leaves) else { continue };
            let mut start = 0.0;
            for walked in 0..count {
                if start >= shared - EPSILON {
                    break;
                }
                // Walked from the target the right of a piece is its left walked from the source.
                let piece = if leaves { walked } else { count - 1 - walked };
                let shift = &mut shifts[piece];
                if shift.is_none() {
                    *shift = Some(if leaves { place } else { -place } / rail);
                }
                start += length(piece);
            }
        }
        shifts.iter().any(|shift| shift.is_some_and(|shift| shift != 0.0)).then(|| shifts.into_iter().map(|shift| shift.unwrap_or(0.0)).collect())
    }
}

/// Crossings of an orthogonal polyline, its first point included.
pub fn polyline_crossings(points: &[(i32, i32)], width: usize) -> Vec<usize> {
    let steps: i32 = points.windows(2).map(|pair| (pair[1].0 - pair[0].0).abs().max((pair[1].1 - pair[0].1).abs())).sum();
    let mut crossings = Vec::with_capacity(1 + steps as usize);
    crossings.push(points[0].1 as usize * width + points[0].0 as usize);
    for pair in points.windows(2) {
        crossings.extend(straight_line_crossings(pair[0], pair[1], width));
    }
    crossings
}

/// Crossings of a straight line from point to point, excluding the start.
pub fn straight_line_crossings(from: (i32, i32), to: (i32, i32), width_rails: usize) -> impl Iterator<Item = usize> {
    let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    (1..=steps).map(move |step| (from.1 + step * dy) as usize * width_rails + (from.0 + step * dx) as usize)
}

/// The side of `crossing` its neighbour `other` lies on.
pub(crate) fn side_toward(crossing: usize, other: usize, width: usize) -> Side {
    if other == crossing + 1 {
        RIGHT
    } else if other + 1 == crossing {
        LEFT
    } else if other + width == crossing {
        UP
    } else {
        DOWN
    }
}

/// The two sides of the crossing at `index` of a route that its line takes there: the sides of its neighbours on
/// the route; at an end of the route the side of its node, across from the side of the port.
pub(crate) fn line_sides(route: &Route, index: usize, width: usize) -> [Side; 2] {
    let crossings = &route.crossings;
    let crossing = crossings[index];
    let before = if index > 0 {
        side_toward(crossing, crossings[index - 1], width)
    } else {
        OPPOSITE_SIDE[route.source_side]
    };
    let after = if index + 1 < crossings.len() {
        side_toward(crossing, crossings[index + 1], width)
    } else {
        OPPOSITE_SIDE[route.target_side]
    };
    [before, after]
}

/// A crossroads, a junction: of the lines at one point, read each by the two sides it takes
/// there, two share neither side — one passes across the other with no merge between them — and some line turns
/// there. Lines that share a side merge or fork: a merge or a fork alone is no junction, however many sides it
/// gathers, and so is a crossing where nothing turns.
pub(crate) fn crossroads(lines: &[[Side; 2]]) -> bool {
    let turns = lines.iter().any(|&[a, b]| b != OPPOSITE_SIDE[a]);
    turns
        && lines.iter().enumerate().any(|(index, &[a, b])| {
            lines[index + 1..].iter().any(|&[c, d]| a != c && a != d && b != c && b != d)
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::slots::{LEFT, RIGHT, Side, UP};

    /// A bus laid by hand: the fan cfg out of meta into proc and rest down one corridor, and s5 from fed joining m4's
    /// stretch into proc. No engine lays it by itself, so the tests built on it stand for the case.
    const BUS: &str = r#"{"nodes":[{"id":"meta","name":"Meta"},{"id":"fed","name":"Fed"},{"id":"proc","name":"Proc"},{"id":"rest","name":"Rest"}],
        "fans":[{"id":"cfg"}],
        "relations":[{"id":"m3","from":"meta","to":"rest","fan":"cfg"},{"id":"m4","from":"meta","to":"proc","fan":"cfg"},
            {"id":"s5","from":"fed","to":"proc"}]}"#;

    /// `read` of the graph, the router with every route taken away, and the routes of m3, m4 and s5 laid by hand: m4 and
    /// m3 out of meta's right down the corridor between the columns into proc's and rest's left, s5 out of fed's top
    /// onto that corridor above proc and into proc's left.
    pub(crate) fn bus_by_hand<R>(read: impl FnOnce(&crate::graph::DiagramGraph, &mut super::Router, [super::Route; 3]) -> R) -> R {
        let settings = crate::settings::Settings::for_tests();
        let spec = crate::spec::tests::spec_from_json(BUS);
        let sizes = crate::sizes::RailSizes::new(&spec, &settings.sizes, &settings.tags, &settings.grid);
        let graph = crate::graph::DiagramGraph::with_spans(&spec, &sizes.node_span).unwrap();
        let mut genes = crate::genes::Laying::from(crate::placement::seeding::initial_placement(&graph, 1, &settings.placement));
        // meta above fed in the first column; proc beside fed and rest under it in the second.
        let slots = [(0, 0), (1, 0), (1, 1), (2, 1)];
        genes.row = slots.iter().map(|slot| slot.0).collect();
        genes.column = slots.iter().map(|slot| slot.1).collect();
        graph.restore_covered(&mut genes);
        genes.split_fans.clear();
        genes.loose_fans.clear();
        let context = crate::routing::evaluation::EvaluationContext::new(&graph, &sizes, &settings);
        let mut router = crate::routing::evaluation::evaluate(&context, &genes, None).router;
        let [meta, fed, proc, rest] = [0, 1, 2, 3];
        let laid: Vec<super::Route> = (0..3).map(|edge| router.routes[edge].clone().expect("routed")).collect();
        for edge in 0..3 {
            router.release(edge);
        }
        let port = |router: &mut super::Router, node: usize, side: Side| {
            let offset = router.slots.ports.iter().find(|port| port.node == node && port.side == side).map(|port| port.offset).unwrap_or(0);
            router.port_at(node, side, offset, false).expect("a port of the side")
        };
        let (out, into_proc, into_rest, up) = (port(&mut router, meta, RIGHT), port(&mut router, proc, LEFT), port(&mut router, rest, LEFT), port(&mut router, fed, UP));
        let at = |router: &super::Router, id: usize| (router.slots.ports[id].x, router.slots.ports[id].y);
        let [(meta_x, meta_y), (proc_x, proc_y), (rest_x, rest_y), (fed_x, fed_y)] = [out, into_proc, into_rest, up].map(|id| at(&router, id));
        // The corridor between the columns, and the one between meta's row and fed's.
        let (corridor_x, corridor_y) = ((meta_x + proc_x) / 2, (meta_y + fed_y) / 2);
        let m3 = router.moved_route(&laid[0], vec![(meta_x, meta_y), (corridor_x, meta_y), (corridor_x, rest_y), (rest_x, rest_y)], [out, into_rest]);
        let m4 = router.moved_route(&laid[1], vec![(meta_x, meta_y), (corridor_x, meta_y), (corridor_x, proc_y), (proc_x, proc_y)], [out, into_proc]);
        let s5 = router.moved_route(
            &laid[2],
            vec![(fed_x, fed_y), (fed_x, corridor_y), (corridor_x, corridor_y), (corridor_x, proc_y), (proc_x, proc_y)],
            [up, into_proc],
        );
        read(&graph, &mut router, [m3, m4, s5])
    }

    #[test]
    fn a_line_never_shares_a_stretch_with_lines_it_shares_no_end_with() {
        bus_by_hand(|_, router, [m3, m4, s5]| {
            assert!(router.compatible(&m4), "m4 alone");
            router.commit(m4);
            // A fan into proc: s5 joins m4's stretch into the port they both enter.
            assert!(router.compatible(&s5), "s5 joins m4 into proc: one target, a lawful fan");
            router.commit(s5.clone());
            // m3, of m4's own group, would run on the stretch s5 joined, on past proc to rest: s5 and m3 share no end.
            assert!(!router.compatible(&m3), "m3 on s5's stretch: a bus");
            // The other way round: the fan laid first, s5 may not join a stretch whose lines enter two nodes.
            router.release(s5.edge);
            router.commit(m3);
            assert!(!router.compatible(&s5), "s5 on the fan's stretch past proc: a bus");
        });
    }
}
